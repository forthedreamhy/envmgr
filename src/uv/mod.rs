pub mod types;

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{OnceLock, RwLock};
use std::time::{Duration, Instant};

use regex::Regex;
use serde::Deserialize;

use crate::cleanup::{clean_dir_contents, clean_temp_entries, format_bytes};
use crate::util::{
    EmitFn, clean_path, clean_path_string, first_non_empty, run_command_capture,
    run_command_streaming, user_home_dir,
};

pub use types::*;

const UV_ENV: &[(&str, &str)] = &[
    ("NO_COLOR", "1"),
    ("CLICOLOR", "0"),
    ("CLICOLOR_FORCE", "0"),
];

#[derive(Debug, Clone, Default)]
struct UvDirsCache {
    python_dir: String,
    tool_dir: String,
    cache_dir: String,
}

fn prerelease_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)(a|b|rc|alpha|beta|dev)\d*").expect("valid prerelease regex")
    })
}

fn tool_header_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"^([^\s]+)\s+v?([^\s]+)(?:\s+\[python\s+([^\]]+)\])?")
            .expect("valid tool header regex")
    })
}

/// Wraps calls to the local `uv` CLI binary.
pub struct Client {
    binary: String,
    dirs_cache: RwLock<Option<UvDirsCache>>,
    cache_size_cache: RwLock<Option<(String, Instant)>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// Locates `uv` on the host and constructs a Client.
    pub fn new() -> Self {
        Self {
            binary: find_uv_binary(),
            dirs_cache: RwLock::new(None),
            cache_size_cache: RwLock::new(None),
        }
    }

    /// Constructs a Client pinned to a specific uv binary path.
    pub fn with_binary(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            dirs_cache: RwLock::new(None),
            cache_size_cache: RwLock::new(None),
        }
    }

    /// Invalidates cached `uv cache size` so the next overview recomputes disk usage.
    pub fn invalidate_cache_size(&self) {
        if let Ok(mut guard) = self.cache_size_cache.write() {
            *guard = None;
        }
    }

    /// Executes a uv subcommand and returns `(stdout, stderr, status_result)`.
    pub async fn run(&self, dir: &str, args: &[String]) -> (String, String, Result<(), String>) {
        run_command_capture(&self.binary, dir, UV_ENV, args).await
    }

    /// Runs a uv subcommand and emits output lines in real time.
    pub async fn run_streaming(
        &self,
        dir: &str,
        on_line: Option<EmitFn>,
        args: &[String],
    ) -> Result<(), String> {
        run_command_streaming(&self.binary, dir, UV_ENV, args, on_line).await
    }

    /// Gathers uv version, dirs, global pin, installed Pythons, and installed tools.
    /// Static directory paths and cache size are cached briefly unless `force_refresh` is true.
    pub async fn overview(&self, force_refresh: bool) -> OverviewResponse {
        let mut resp = OverviewResponse {
            info: Info {
                binary_path: self.binary.clone(),
                ..Default::default()
            },
            installed_pythons: Vec::new(),
            tools: Vec::new(),
        };

        let (ver_out, ver_err, err) = self.run("", &[String::from("--version")]).await;
        if let Err(e) = err {
            resp.info.available = false;
            resp.info.error = format!(
                "未检测到可用 uv 命令: {}",
                first_non_empty(&[ver_err.trim(), &e])
            );
            return resp;
        }
        resp.info.available = true;
        resp.info.version = ver_out.trim().to_string();

        let cached_dirs = if force_refresh {
            None
        } else {
            self.dirs_cache.read().ok().and_then(|g| g.clone())
        };

        let cached_size = if force_refresh {
            None
        } else {
            self.cache_size_cache.read().ok().and_then(|g| {
                g.as_ref()
                    .filter(|(_, at)| at.elapsed() < Duration::from_secs(60))
                    .map(|(s, _)| s.clone())
            })
        };

        let global_pin_args = vec_str(&["python", "pin", "--global"]);

        let (dirs_res, cache_size_res, global_pin_res, default_py_res, list_res) = tokio::join!(
            async {
                if let Some(dirs) = cached_dirs {
                    return dirs;
                }
                let py_dir_args = vec_str(&["python", "dir"]);
                let tool_dir_args = vec_str(&["tool", "dir"]);
                let cache_dir_args = vec_str(&["cache", "dir"]);
                let (py_res, tool_res, cache_res) = tokio::join!(
                    self.run("", &py_dir_args),
                    self.run("", &tool_dir_args),
                    self.run("", &cache_dir_args),
                );
                let dirs = UvDirsCache {
                    python_dir: if py_res.2.is_ok() {
                        py_res.0.trim().to_string()
                    } else {
                        String::new()
                    },
                    tool_dir: if tool_res.2.is_ok() {
                        tool_res.0.trim().to_string()
                    } else {
                        String::new()
                    },
                    cache_dir: if cache_res.2.is_ok() {
                        cache_res.0.trim().to_string()
                    } else {
                        String::new()
                    },
                };
                if (!dirs.python_dir.is_empty()
                    || !dirs.tool_dir.is_empty()
                    || !dirs.cache_dir.is_empty())
                    && let Ok(mut guard) = self.dirs_cache.write()
                {
                    *guard = Some(dirs.clone());
                }
                dirs
            },
            async {
                if let Some(size) = cached_size {
                    return size;
                }
                let cache_size_args = vec_str(&[
                    "cache",
                    "size",
                    "--human",
                    "--preview-features",
                    "cache-size",
                ]);
                let (out, _, res) = self.run("", &cache_size_args).await;
                if res.is_ok() {
                    let s = out.trim().to_string();
                    if let Ok(mut guard) = self.cache_size_cache.write() {
                        *guard = Some((s.clone(), Instant::now()));
                    }
                    s
                } else {
                    String::new()
                }
            },
            self.run("", &global_pin_args),
            async {
                let (v_out, _, v_err) = self
                    .run(
                        "",
                        &vec_str(&["python", "find", "--no-project", "--show-version"]),
                    )
                    .await;
                let (p_out, _, p_err) = self
                    .run("", &vec_str(&["python", "find", "--no-project"]))
                    .await;
                (
                    if v_err.is_ok() {
                        v_out.trim().to_string()
                    } else {
                        String::new()
                    },
                    if p_err.is_ok() {
                        p_out.trim().to_string()
                    } else {
                        String::new()
                    },
                )
            },
            async {
                let (py_out, _, py_err) = self
                    .run(
                        "",
                        &vec_str(&[
                            "python",
                            "list",
                            "--only-installed",
                            "--output-format",
                            "json",
                        ]),
                    )
                    .await;
                let installed = if py_err.is_ok() {
                    parse_python_list_json(&py_out).unwrap_or_default()
                } else {
                    Vec::new()
                };
                let (tool_out, _, tool_err) = self
                    .run("", &vec_str(&["tool", "list", "--show-python"]))
                    .await;
                let tools = if tool_err.is_ok() {
                    parse_tool_list(&tool_out)
                } else {
                    Vec::new()
                };
                (installed, tools)
            }
        );

        resp.info.python_dir = dirs_res.python_dir;
        resp.info.tool_dir = dirs_res.tool_dir;
        resp.info.cache_dir = dirs_res.cache_dir;
        resp.info.cache_size = cache_size_res;
        if global_pin_res.2.is_ok() {
            resp.info.global_pin = global_pin_res.0.trim().to_string();
        }
        resp.info.default_python_version = default_py_res.0;
        resp.info.default_python_path = default_py_res.1;

        let (mut installed, tools) = list_res;
        for entry in &mut installed {
            if matches_pin(entry, &resp.info.global_pin) {
                entry.is_global_pin = true;
            }
        }
        resp.installed_pythons = installed;
        resp.tools = tools;
        resp
    }

    /// Returns all installed + downloadable Python versions from `uv python list --output-format json`.
    pub async fn python_catalog(
        &self,
        all_versions: bool,
        folder_dir: &str,
    ) -> Result<Vec<PythonEntry>, String> {
        let mut args = vec_str(&["python", "list", "--output-format", "json"]);
        if all_versions {
            args.push("--all-versions".to_string());
        }

        let (out, stderr, err) = self.run("", &args).await;
        if let Err(e) = err {
            return Err(format!(
                "获取 uv Python 列表失败: {}",
                first_non_empty(&[stderr.trim(), &e])
            ));
        }

        let mut entries = parse_python_list_json(&out)?;

        let (p_out, _, p_err) = self.run("", &vec_str(&["python", "pin", "--global"])).await;
        let global_pin = if p_err.is_ok() {
            p_out.trim().to_string()
        } else {
            String::new()
        };
        let folder_pin = if !folder_dir.trim().is_empty() {
            read_local_python_pin(folder_dir)
        } else {
            String::new()
        };

        for entry in &mut entries {
            if matches_pin(entry, &global_pin) {
                entry.is_global_pin = true;
            }
            if matches_pin(entry, &folder_pin) {
                entry.is_folder_pin = true;
            }
        }
        Ok(entries)
    }

    /// Inspects uv's Python pin and venv status for a specific directory.
    pub async fn folder(&self, dir: &str) -> Result<FolderStatus, String> {
        let clean_dir = clean_path_string(dir);
        let mut status = FolderStatus {
            dir: clean_dir.clone(),
            ..Default::default()
        };
        let dir_path = Path::new(&clean_dir);
        if !dir_path.is_dir() {
            status.exists = false;
            return Ok(status);
        }
        status.exists = true;

        let pin_file = dir_path.join(".python-version");
        if let Ok(raw) = fs::read_to_string(&pin_file) {
            status.pin_file = pin_file.to_string_lossy().into_owned();
            status.pinned_version = raw.trim().to_string();
        }
        if dir_path.join(".venv").is_dir() {
            status.has_venv = true;
        }
        if dir_path.join("pyproject.toml").is_file() {
            status.has_pyproject = true;
        }

        let find_ver_args = vec_str(&["python", "find", "--show-version"]);
        let find_path_args = vec_str(&["python", "find"]);
        let ((v_out, _, v_err), (p_out, _, p_err)) = tokio::join!(
            self.run(&clean_dir, &find_ver_args),
            self.run(&clean_dir, &find_path_args),
        );
        if v_err.is_ok() {
            status.resolved_version = v_out.trim().to_string();
        }
        if p_err.is_ok() {
            status.resolved_path = p_out.trim().to_string();
        }

        Ok(status)
    }

    /// Cleans uv Python/tool temporary installation leftovers (`.temp` / `.tmp*`)
    /// and clears the uv package/archive cache without removing installed Pythons or tools.
    pub async fn clean_downloads(&self, emit: Option<EmitFn>) -> Result<(), String> {
        let log_line = |msg: String| {
            if let Some(ref cb) = emit {
                cb(msg);
            }
        };

        let (_, ver_err, err) = self.run("", &[String::from("--version")]).await;
        if let Err(e) = err {
            return Err(format!(
                "未检测到可用 uv 命令: {}",
                first_non_empty(&[ver_err.trim(), &e])
            ));
        }

        let mut total_removed: usize = 0;
        let mut total_freed: u64 = 0;
        let mut all_warnings: Vec<String> = Vec::new();

        let mut clean_install_dir = |label: &str, dir: &str| {
            let dir = dir.trim();
            if dir.is_empty() {
                return;
            }
            let temp_dir = Path::new(dir).join(".temp");
            if let Ok(meta) = fs::symlink_metadata(&temp_dir)
                && meta.is_dir()
                && !meta.file_type().is_symlink()
            {
                let temp_dir_str = temp_dir.to_string_lossy().into_owned();
                log_line(format!("正在清理 {label} 临时目录：{temp_dir_str}"));
                let stats = clean_dir_contents(&temp_dir_str);
                total_removed += stats.removed;
                total_freed += stats.freed;
                all_warnings.extend(stats.warnings);
                if stats.removed > 0 {
                    log_line(format!(
                        "已清理 {label} .temp 目录：移除 {} 项，释放 {}",
                        stats.removed,
                        format_bytes(stats.freed)
                    ));
                } else {
                    log_line(format!("{label} .temp 目录无残留文件"));
                }
            }

            let tmp_stats = clean_temp_entries(dir, 0);
            total_removed += tmp_stats.removed;
            total_freed += tmp_stats.freed;
            all_warnings.extend(tmp_stats.warnings);
            if tmp_stats.removed > 0 {
                log_line(format!(
                    "已清理 {label} 临时残留：移除 {} 项，释放 {}",
                    tmp_stats.removed,
                    format_bytes(tmp_stats.freed)
                ));
            }
        };

        let (py_dir_out, _, py_dir_err) = self.run("", &vec_str(&["python", "dir"])).await;
        if py_dir_err.is_ok() {
            clean_install_dir("Python 安装", &py_dir_out);
        }
        let (tool_dir_out, _, tool_dir_err) = self.run("", &vec_str(&["tool", "dir"])).await;
        if tool_dir_err.is_ok() {
            clean_install_dir("全局工具", &tool_dir_out);
        }

        let (cache_dir_out, _, cache_dir_err) = self.run("", &vec_str(&["cache", "dir"])).await;
        let cache_dir = if cache_dir_err.is_ok() {
            cache_dir_out.trim().to_string()
        } else {
            String::new()
        };

        let (cache_size_out, _, cache_size_err) = self
            .run(
                "",
                &vec_str(&[
                    "cache",
                    "size",
                    "--human",
                    "--preview-features",
                    "cache-size",
                ]),
            )
            .await;
        let cache_size = if cache_size_err.is_ok() {
            cache_size_out.trim().to_string()
        } else {
            String::new()
        };

        if !cache_dir.is_empty() && !cache_size.is_empty() {
            log_line(format!(
                "正在清理 uv 缓存 ({cache_dir}，当前占用 {cache_size})：$ uv cache clean"
            ));
        } else if !cache_dir.is_empty() {
            log_line(format!("正在清理 uv 缓存 ({cache_dir})：$ uv cache clean"));
        } else {
            log_line("正在执行：$ uv cache clean".to_string());
        }

        if let Err(err) = self
            .run_streaming("", emit.clone(), &vec_str(&["cache", "clean"]))
            .await
        {
            return Err(format!("执行 uv cache clean 失败: {err}"));
        }

        for w in all_warnings {
            log_line(format!("[提示] {w}"));
        }
        if total_removed > 0 {
            log_line(format!(
                "清理汇总：已清空 uv 缓存，并额外移除安装残留 {total_removed} 项（释放 {}）；已安装 Python 与全局工具未受影响",
                format_bytes(total_freed)
            ));
        } else {
            log_line("清理汇总：已清空 uv 缓存，未发现额外安装临时残留（已安装 Python 与全局工具未受影响）".to_string());
        }
        Ok(())
    }
}

fn find_uv_binary() -> String {
    if let Ok(p) = which::which("uv") {
        return p.to_string_lossy().into_owned();
    }
    let home = user_home_dir();
    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(ref h) = home {
        candidates.push(h.join(".local").join("bin").join("uv.exe"));
        candidates.push(h.join(".local").join("bin").join("uv"));
        candidates.push(h.join(".cargo").join("bin").join("uv.exe"));
        candidates.push(h.join("scoop").join("shims").join("uv.exe"));
    }
    candidates.push(PathBuf::from("/usr/local/bin/uv"));
    candidates.push(PathBuf::from("/opt/homebrew/bin/uv"));

    for c in candidates {
        if c.is_file() {
            return c.to_string_lossy().into_owned();
        }
    }
    "uv".to_string()
}

/// Parses the JSON array from `uv python list --output-format json`.
pub fn parse_python_list_json(raw: &str) -> Result<Vec<PythonEntry>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "[]" {
        return Ok(Vec::new());
    }

    #[derive(Deserialize)]
    struct RawPythonItem {
        #[serde(default, deserialize_with = "deserialize_null_default")]
        key: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        version: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        version_parts: PythonVersionParts,
        #[serde(default)]
        path: Option<String>,
        #[serde(default)]
        symlink: Option<String>,
        #[serde(default)]
        url: Option<String>,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        os: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        variant: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        implementation: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        arch: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        libc: String,
    }

    let raw_items: Vec<RawPythonItem> =
        serde_json::from_str(trimmed).map_err(|e| format!("解析 uv python list JSON 失败: {e}"))?;

    let mut out: Vec<PythonEntry> = Vec::with_capacity(raw_items.len());
    let mut index_by_key: HashMap<String, usize> = HashMap::with_capacity(raw_items.len());

    for r in raw_items {
        let path_val = r.path.unwrap_or_default();
        let entry = PythonEntry {
            key: r.key,
            is_prerelease: prerelease_regex().is_match(&r.version),
            version: r.version,
            version_parts: r.version_parts,
            installed: !path_val.is_empty(),
            path: path_val,
            symlink: r.symlink.unwrap_or_default(),
            url: r.url.unwrap_or_default(),
            os: r.os,
            variant: r.variant,
            implementation: r.implementation,
            arch: r.arch,
            libc: r.libc,
            is_global_pin: false,
            is_folder_pin: false,
        };
        let dedupe_key = python_entry_dedupe_key(&entry);
        if let Some(&idx) = index_by_key.get(&dedupe_key) {
            let existing = std::mem::take(&mut out[idx]);
            out[idx] = merge_python_entry(existing, entry);
            continue;
        }
        index_by_key.insert(dedupe_key, out.len());
        out.push(entry);
    }

    Ok(out)
}

fn python_entry_dedupe_key(e: &PythonEntry) -> String {
    let k = e.key.trim();
    if !k.is_empty() {
        return k.to_lowercase();
    }
    format!(
        "{}|{}|{}|{}|{}",
        e.implementation, e.version, e.variant, e.os, e.arch
    )
    .to_lowercase()
}

fn merge_python_entry(existing: PythonEntry, candidate: PythonEntry) -> PythonEntry {
    let (mut winner, other) = if python_entry_rank(&candidate) > python_entry_rank(&existing) {
        (candidate, existing)
    } else {
        (existing, candidate)
    };
    if winner.url.is_empty() && !other.url.is_empty() {
        winner.url = other.url;
    }
    if winner.path.is_empty() && !other.path.is_empty() {
        winner.path = other.path;
        winner.installed = true;
    }
    winner
}

fn python_entry_rank(e: &PythonEntry) -> i32 {
    if !e.installed {
        return 0;
    }
    let mut score = 10;
    if e.symlink.is_empty() {
        score += 4;
    }
    if !is_shim_path(&e.path) {
        score += 8;
    }
    score
}

fn is_shim_path(p: &str) -> bool {
    let norm = p.replace('\\', "/").to_lowercase();
    norm.contains("/shims/")
}

/// Parses the output of `uv tool list --show-python`.
pub fn parse_tool_list(raw: &str) -> Vec<ToolEntry> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("No tools installed") {
        return Vec::new();
    }

    let mut tools: Vec<ToolEntry> = Vec::new();
    for line in trimmed.split('\n') {
        let line = line.trim_end_matches('\r');
        if line.trim().is_empty() {
            continue;
        }
        if let Some(rest) = line.strip_prefix("- ") {
            if let Some(last) = tools.last_mut() {
                let exe = rest.trim();
                if !exe.is_empty() {
                    last.executables.push(exe.to_string());
                }
            }
            continue;
        }
        if let Some(caps) = tool_header_regex().captures(line.trim()) {
            tools.push(ToolEntry {
                name: caps.get(1).map(|m| m.as_str()).unwrap_or("").to_string(),
                version: caps.get(2).map(|m| m.as_str()).unwrap_or("").to_string(),
                python: caps
                    .get(3)
                    .map(|m| m.as_str().trim())
                    .unwrap_or("")
                    .to_string(),
                executables: Vec::new(),
            });
        }
    }
    tools
}

fn read_local_python_pin(dir: &str) -> String {
    let pin_path = clean_path(dir).join(".python-version");
    let Ok(raw) = fs::read_to_string(pin_path) else {
        return String::new();
    };
    raw.trim()
        .lines()
        .next()
        .map(|l| l.trim().to_string())
        .unwrap_or_default()
}

pub fn matches_pin(entry: &PythonEntry, pin: &str) -> bool {
    let p = pin.trim();
    if p.is_empty() {
        return false;
    }
    let low_pin = p.to_lowercase();
    if entry.version.eq_ignore_ascii_case(p) || entry.key.eq_ignore_ascii_case(p) {
        return true;
    }
    // Match e.g. "3.12" against default cpython 3.12.x
    if entry.implementation.eq_ignore_ascii_case("cpython")
        && (entry.variant.is_empty() || entry.variant == "default")
        && entry
            .version
            .to_lowercase()
            .starts_with(&format!("{low_pin}."))
    {
        return true;
    }
    false
}

fn vec_str(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_parse_python_list_json() {
        let raw = r#"[
            {
                "key": "cpython-3.14.0a1-windows-x86_64-none",
                "version": "3.14.0a1",
                "version_parts": {"major": 3, "minor": 14, "patch": 0},
                "path": null,
                "symlink": null,
                "url": "https://example.com/3.14.0a1.tar.gz",
                "os": "windows",
                "variant": "default",
                "implementation": "cpython",
                "arch": "x86_64",
                "libc": "none"
            },
            {
                "key": "cpython-3.12.16-windows-x86_64-none",
                "version": "3.12.16",
                "version_parts": {"major": 3, "minor": 12, "patch": 16},
                "path": "C:\\Users\\Demo\\AppData\\Roaming\\uv\\python\\cpython-3.12.16\\python.exe",
                "symlink": null,
                "url": "https://example.com/3.12.16.tar.gz",
                "os": "windows",
                "variant": "default",
                "implementation": "cpython",
                "arch": "x86_64",
                "libc": "none"
            }
        ]"#;

        let items = parse_python_list_json(raw).unwrap();
        assert_eq!(items.len(), 2);
        assert!(items[0].is_prerelease && !items[0].installed);
        assert!(!items[1].is_prerelease && items[1].installed);
        assert!(matches_pin(&items[1], "3.12"));
        assert!(matches_pin(&items[1], "3.12.16"));
    }

    #[test]
    fn test_parse_python_list_json_deduplicates_shims_and_copies() {
        let raw = r#"[
            {
                "key": "cpython-3.14.11-windows-x86_64-none",
                "version": "3.14.11",
                "version_parts": {"major": 3, "minor": 14, "patch": 11},
                "path": "D:\\Software\\Scoop\\scoop\\persist\\uv\\python\\shims\\python3.exe",
                "symlink": null,
                "url": null,
                "os": "windows",
                "variant": "default",
                "implementation": "cpython",
                "arch": "x86_64",
                "libc": "none"
            },
            {
                "key": "cpython-3.14.11-windows-x86_64-none",
                "version": "3.14.11",
                "version_parts": {"major": 3, "minor": 14, "patch": 11},
                "path": "D:\\Software\\Scoop\\scoop\\persist\\uv\\python\\versions\\cpython-3.14.11-windows-x86_64-none\\python.exe",
                "symlink": null,
                "url": null,
                "os": "windows",
                "variant": "default",
                "implementation": "cpython",
                "arch": "x86_64",
                "libc": "none"
            },
            {
                "key": "cpython-3.14.11-windows-x86_64-none",
                "version": "3.14.11",
                "version_parts": {"major": 3, "minor": 14, "patch": 11},
                "path": null,
                "symlink": null,
                "url": "https://example.com/cpython-3.14.11.tar.gz",
                "os": "windows",
                "variant": "default",
                "implementation": "cpython",
                "arch": "x86_64",
                "libc": "none"
            }
        ]"#;

        let items = parse_python_list_json(raw).unwrap();
        assert_eq!(items.len(), 1);
        let got = &items[0];
        let want_path = r"D:\Software\Scoop\scoop\persist\uv\python\versions\cpython-3.14.11-windows-x86_64-none\python.exe";
        assert_eq!(got.path, want_path);
        assert!(got.installed);
        assert_eq!(got.url, "https://example.com/cpython-3.14.11.tar.gz");
    }

    #[test]
    fn test_parse_tool_list() {
        let raw =
            "ruff v0.8.4 [python 3.12.16]\n- ruff.exe\nhttpie v3.2.4\n- http.exe\n- https.exe\n";
        let tools = parse_tool_list(raw);
        assert_eq!(tools.len(), 2);
        assert_eq!(tools[0].name, "ruff");
        assert_eq!(tools[0].version, "0.8.4");
        assert_eq!(tools[0].python, "3.12.16");
        assert_eq!(tools[0].executables, vec!["ruff.exe"]);
        assert_eq!(tools[1].name, "httpie");
        assert_eq!(tools[1].executables, vec!["http.exe", "https.exe"]);
        assert!(parse_tool_list("No tools installed\n").is_empty());
    }

    #[test]
    fn test_clean_dir_contents_and_temp_entries() {
        let py_dir = TempDir::new().unwrap();
        let temp_dir = py_dir.path().join(".temp");
        fs::create_dir_all(temp_dir.join("cpython-staging")).unwrap();
        fs::write(
            temp_dir.join("cpython-staging").join("archive.tar.gz"),
            b"abcdef",
        )
        .unwrap();

        let keep_dir = py_dir.path().join("cpython-3.14.11-windows-x86_64-none");
        fs::create_dir_all(&keep_dir).unwrap();
        let keep_files = vec![
            py_dir.path().join(".gitignore"),
            py_dir.path().join(".lock"),
            keep_dir.join("python.exe"),
        ];
        for p in &keep_files {
            fs::write(p, b"keep").unwrap();
        }
        fs::write(py_dir.path().join(".tmp-python.download"), b"1234").unwrap();

        let stats = clean_dir_contents(&temp_dir.to_string_lossy());
        assert!(stats.warnings.is_empty());
        assert_eq!(stats.removed, 1);
        assert_eq!(stats.freed, 6);
        assert!(temp_dir.is_dir());

        let tmp_stats = clean_temp_entries(&py_dir.path().to_string_lossy(), 0);
        assert!(tmp_stats.warnings.is_empty());
        assert_eq!(tmp_stats.removed, 1);
        assert_eq!(tmp_stats.freed, 4);
        for p in &keep_files {
            assert!(p.exists(), "expected {} to remain untouched", p.display());
        }
    }
}
