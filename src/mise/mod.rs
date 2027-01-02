pub mod types;

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::time::{Duration, Instant};

use serde::Deserialize;

use crate::cleanup::{clean_dir_contents, clean_temp_entries, format_bytes, measure_path_bytes};
use crate::util::{
    EmitFn, clean_path, clean_path_string, first_non_empty, is_under_dir, run_command_capture,
    run_command_streaming, same_path, strip_ansi, user_home_dir, validate_arg,
};

pub use types::*;

const MISE_ENV: &[(&str, &str)] = &[
    ("NO_COLOR", "1"),
    ("CLICOLOR", "0"),
    ("CLICOLOR_FORCE", "0"),
    ("MISE_YES", "1"),
];

type RemoteVersionCache = HashMap<(String, bool), (Vec<RemoteVersion>, Instant)>;

/// Wraps calls to the local `mise` CLI binary.
pub struct Client {
    binary: String,
    registry_cache: RwLock<Option<(Vec<RegistryTool>, Instant)>>,
    doctor_cache: RwLock<Option<(DoctorInfo, Instant)>>,
    remote_cache: RwLock<RemoteVersionCache>,
    outdated_cache: RwLock<Option<(Vec<OutdatedTool>, Instant)>>,
}

impl Default for Client {
    fn default() -> Self {
        Self::new()
    }
}

impl Client {
    /// Locates `mise` on the host and constructs a Client.
    pub fn new() -> Self {
        Self {
            binary: find_mise_binary(),
            registry_cache: RwLock::new(None),
            doctor_cache: RwLock::new(None),
            remote_cache: RwLock::new(HashMap::new()),
            outdated_cache: RwLock::new(None),
        }
    }

    /// Constructs a Client pinned to a specific mise binary path.
    pub fn with_binary(binary: impl Into<String>) -> Self {
        Self {
            binary: binary.into(),
            registry_cache: RwLock::new(None),
            doctor_cache: RwLock::new(None),
            remote_cache: RwLock::new(HashMap::new()),
            outdated_cache: RwLock::new(None),
        }
    }

    /// Clears mutation-sensitive caches so subsequent queries reflect fresh local state.
    pub fn invalidate_caches(&self) {
        if let Ok(mut guard) = self.outdated_cache.write() {
            *guard = None;
        }
    }

    /// Returns the resolved path or command name of mise.
    pub fn binary(&self) -> &str {
        &self.binary
    }

    /// Executes a mise subcommand and returns `(stdout, stderr, status_result)`.
    pub async fn run(&self, dir: &str, args: &[String]) -> (String, String, Result<(), String>) {
        run_command_capture(&self.binary, dir, MISE_ENV, args).await
    }

    /// Executes a mise subcommand and streams combined stdout/stderr lines.
    pub async fn run_streaming(
        &self,
        dir: &str,
        on_line: Option<EmitFn>,
        args: &[String],
    ) -> Result<(), String> {
        run_command_streaming(&self.binary, dir, MISE_ENV, args, on_line).await
    }

    /// Returns mise version, directories, and global config info.
    pub async fn doctor(&self, force_refresh: bool) -> Result<DoctorInfo, String> {
        if !force_refresh {
            let guard = self.doctor_cache.read().expect("doctor read lock");
            if let Some((ref cached, at)) = *guard
                && at.elapsed() < Duration::from_secs(30)
            {
                return Ok(cached.clone());
            }
        }

        let (ver_out, ver_err, err) = self.run("", &[String::from("--version")]).await;
        if let Err(e) = err {
            return Err(format!("无法执行 mise: {e} ({})", ver_err.trim()));
        }

        let (doc_out, _, doc_err) = self
            .run("", &[String::from("doctor"), String::from("--json")])
            .await;

        let mut info = DoctorInfo {
            version: ver_out.trim().to_string(),
            binary_path: self.binary.clone(),
            activated: false,
            config_files: Vec::new(),
            dirs: BTreeMap::new(),
            global_config_path: String::new(),
        };

        if doc_err.is_ok() && !doc_out.trim().is_empty() {
            #[derive(Deserialize)]
            struct RawDoctor {
                #[serde(default, deserialize_with = "deserialize_null_default")]
                activated: bool,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                config_files: Vec<String>,
                #[serde(default, deserialize_with = "deserialize_null_default")]
                dirs: BTreeMap<String, String>,
            }
            if let Ok(raw) = serde_json::from_str::<RawDoctor>(&doc_out) {
                info.activated = raw.activated;
                info.config_files = raw.config_files;
                info.dirs = raw.dirs;
            }
        }

        if let Some(cfg_dir) = info.dirs.get("config")
            && !cfg_dir.is_empty()
        {
            info.global_config_path = Path::new(cfg_dir)
                .join("config.toml")
                .to_string_lossy()
                .into_owned();
        }

        {
            let mut guard = self.doctor_cache.write().expect("doctor write lock");
            *guard = Some((info.clone(), Instant::now()));
        }

        Ok(info)
    }

    /// Gathers doctor info, global default tools, installed tools, and prunable tools.
    pub async fn overview(&self) -> OverviewResponse {
        let mut resp = OverviewResponse {
            mise_available: false,
            mise_error: String::new(),
            doctor: None,
            global_tools: Vec::new(),
            installed_tools: Vec::new(),
            prunable_tools: Vec::new(),
        };

        let doc = match self.doctor(false).await {
            Ok(d) => d,
            Err(err) => {
                resp.mise_available = false;
                resp.mise_error = err;
                return resp;
            }
        };

        let global_cfg_dir = doc.dirs.get("config").cloned().unwrap_or_default();
        resp.mise_available = true;
        resp.doctor = Some(doc);

        let global_args = vec_str(&["ls", "--global", "--json"]);
        let inst_args = vec_str(&["ls", "--installed", "--json"]);
        let prune_args = vec_str(&["ls", "--prunable", "--json"]);

        let ((g_out, _, g_err), (i_out, _, i_err), (p_out, _, p_err)) = tokio::join!(
            self.run("", &global_args),
            self.run("", &inst_args),
            self.run("", &prune_args),
        );

        let mut global_tools = if g_err.is_ok() {
            parse_ls_json(&g_out, &global_cfg_dir).unwrap_or_default()
        } else {
            Vec::new()
        };
        for item in &mut global_tools {
            item.is_global = true;
        }

        let mut inst_tools = if i_err.is_ok() {
            parse_ls_json(&i_out, &global_cfg_dir).unwrap_or_default()
        } else {
            Vec::new()
        };

        let prunable = if p_err.is_ok() {
            parse_ls_json(&p_out, &global_cfg_dir).unwrap_or_default()
        } else {
            Vec::new()
        };

        // Cross-reference global & prunable flags onto installed versions.
        let global_set: HashSet<String> = global_tools
            .iter()
            .map(|g| tool_ver_key(&g.tool, &g.version))
            .collect();
        let prunable_set: HashSet<String> = prunable
            .iter()
            .map(|p| tool_ver_key(&p.tool, &p.version))
            .collect();

        for item in &mut inst_tools {
            let k = tool_ver_key(&item.tool, &item.version);
            if global_set.contains(&k) {
                item.is_global = true;
            }
            if prunable_set.contains(&k) {
                item.is_prunable = true;
            }
        }

        resp.global_tools = global_tools;
        resp.installed_tools = inst_tools;
        resp.prunable_tools = prunable;
        resp
    }

    /// Returns the searchable catalog of tools from `mise registry --json`.
    pub async fn registry(&self, force_refresh: bool) -> Result<Vec<RegistryTool>, String> {
        if !force_refresh {
            let guard = self.registry_cache.read().expect("registry read lock");
            if let Some((ref cached, at)) = *guard
                && !cached.is_empty()
                && at.elapsed() < Duration::from_secs(10 * 60)
            {
                return Ok(cached.clone());
            }
        }

        let (out, stderr, err) = self.run("", &vec_str(&["registry", "--json"])).await;
        if let Err(e) = err {
            return Err(format!("获取工具列表失败: {e} ({})", stderr.trim()));
        }

        let tools: Vec<RegistryTool> =
            serde_json::from_str(&out).map_err(|e| format!("解析 registry JSON 失败: {e}"))?;

        {
            let mut guard = self.registry_cache.write().expect("registry write lock");
            *guard = Some((tools.clone(), Instant::now()));
        }

        Ok(tools)
    }

    /// Returns installable versions for a tool, newest first, annotated with local state.
    /// Remote release lists are cached for 3 minutes unless `force_refresh` is true.
    pub async fn remote_versions(
        &self,
        tool: &str,
        include_prerelease: bool,
        folder_dir: &str,
        force_refresh: bool,
    ) -> Result<Vec<RemoteVersion>, String> {
        validate_arg("工具名", tool)?;
        let tool = tool.trim();
        let cache_key = (tool.to_lowercase(), include_prerelease);

        let mut versions = if !force_refresh
            && let Some(cached) = self.remote_cache.read().ok().and_then(|g| {
                g.get(&cache_key)
                    .filter(|(_, at)| at.elapsed() < Duration::from_secs(180))
                    .map(|(v, _)| v.clone())
            }) {
            cached
        } else {
            let mut args = vec_str(&["ls-remote", "--json"]);
            if include_prerelease {
                args.push("--prerelease".to_string());
            }
            args.push(tool.to_string());

            let (out, stderr, err) = self.run("", &args).await;
            if err.is_err() {
                let msg = first_non_empty(&[stderr.trim(), out.trim()]);
                return Err(format!("获取 {tool} 远程版本失败: {msg}"));
            }

            let parsed = parse_remote_versions(&out)?;
            if let Ok(mut guard) = self.remote_cache.write() {
                if guard.len() >= 64 {
                    guard.retain(|_, (_, at)| at.elapsed() < Duration::from_secs(180));
                }
                guard.insert(cache_key, (parsed.clone(), Instant::now()));
            }
            parsed
        };

        let global_cfg_dir = self
            .doctor(false)
            .await
            .ok()
            .and_then(|d| d.dirs.get("config").cloned())
            .unwrap_or_default();

        let inst_args = vec_str(&["ls", "--installed", "--json", tool]);
        let glob_args = vec_str(&["ls", "--global", "--json", tool]);
        let folder_trimmed = folder_dir.trim().to_string();

        let ((inst_out, _, inst_err), (glob_out, _, glob_err), folder_res) =
            tokio::join!(self.run("", &inst_args), self.run("", &glob_args), async {
                if folder_trimmed.is_empty() {
                    None
                } else {
                    let f_args = vec_str(&["ls", "-C", &folder_trimmed, "--json", tool]);
                    Some(self.run("", &f_args).await)
                }
            });

        let mut installed_set = HashSet::new();
        if inst_err.is_ok()
            && let Ok(parsed) = parse_ls_json(&inst_out, &global_cfg_dir)
        {
            for item in parsed {
                installed_set.insert(item.version);
            }
        }

        let mut global_set = HashSet::new();
        if glob_err.is_ok()
            && let Ok(parsed) = parse_ls_json(&glob_out, &global_cfg_dir)
        {
            for item in parsed {
                global_set.insert(item.version);
            }
        }

        let mut folder_set = HashSet::new();
        if let Some((f_out, _, f_err)) = folder_res
            && f_err.is_ok()
            && let Ok(parsed) = parse_ls_json(&f_out, &global_cfg_dir)
        {
            for item in parsed {
                if item.source.is_some() || item.active {
                    folder_set.insert(item.version);
                }
            }
        }

        for item in &mut versions {
            item.installed = installed_set.contains(&item.version);
            item.is_global = global_set.contains(&item.version);
            item.is_folder_active = folder_set.contains(&item.version);
        }

        Ok(versions)
    }

    /// Queries outdated global tools using `mise outdated --global --bump --json` (cached for 2 minutes).
    pub async fn outdated(&self, force_refresh: bool) -> Result<Vec<OutdatedTool>, String> {
        if !force_refresh
            && let Some(cached) = self.outdated_cache.read().ok().and_then(|g| {
                g.as_ref()
                    .filter(|(_, at)| at.elapsed() < Duration::from_secs(120))
                    .map(|(v, _)| v.clone())
            })
        {
            return Ok(cached);
        }

        let (out, stderr, err) = self
            .run("", &vec_str(&["outdated", "--global", "--bump", "--json"]))
            .await;

        let raw = if err.is_ok() {
            out
        } else {
            // Fallback for older mise versions without `--global` on `outdated`.
            let (fb_out, fb_err, fb_res) = self
                .run("", &vec_str(&["outdated", "--bump", "--json"]))
                .await;
            if fb_res.is_ok() {
                fb_out
            } else {
                let msg = first_non_empty(&[fb_err.trim(), stderr.trim()]);
                return Err(format!("检查可升级版本失败: {msg}"));
            }
        };

        let items = parse_outdated_json(&raw)?;
        if let Ok(mut guard) = self.outdated_cache.write() {
            *guard = Some((items.clone(), Instant::now()));
        }
        Ok(items)
    }

    /// Inspects mise configs and active versions for a chosen directory.
    pub async fn folder(&self, dir: &str) -> Result<FolderStatus, String> {
        let trimmed = dir.trim();
        let clean_dir = clean_path_string(trimmed);
        if trimmed.is_empty() || clean_dir.is_empty() || clean_dir == "." {
            return Err("文件夹路径不能为空".to_string());
        }

        let mut status = FolderStatus {
            dir: clean_dir.clone(),
            exists: false,
            untrusted: false,
            untrusted_message: String::new(),
            configs: Vec::new(),
            tools: Vec::new(),
            local_config_path: String::new(),
            local_config_content: String::new(),
        };

        if !Path::new(&clean_dir).is_dir() {
            status.exists = false;
            return Ok(status);
        }
        status.exists = true;

        let global_cfg_dir = self
            .doctor(false)
            .await
            .ok()
            .and_then(|d| d.dirs.get("config").cloned())
            .unwrap_or_default();

        let (ls_out, ls_err, err) = self
            .run("", &vec_str(&["ls", "-C", &clean_dir, "--json"]))
            .await;
        if let Err(e) = err {
            if is_untrusted_error(&ls_err) || is_untrusted_error(&ls_out) {
                status.untrusted = true;
                status.untrusted_message =
                    first_non_empty(&[ls_err.trim(), ls_out.trim()]).to_string();
                populate_local_config_preview(&mut status);
                return Ok(status);
            }
            return Err(format!(
                "读取目录版本失败: {}",
                first_non_empty(&[ls_err.trim(), &e])
            ));
        }

        let tools = parse_ls_json(&ls_out, &global_cfg_dir)
            .map_err(|e| format!("解析目录版本失败: {e}"))?;
        // Keep only tools that have a source (requested by local or global config) or are active in this folder.
        status.tools = tools
            .into_iter()
            .filter(|t| t.source.is_some() || t.active)
            .collect();

        let (cfg_out, _, cfg_err) = self
            .run("", &vec_str(&["config", "-C", &clean_dir, "--json"]))
            .await;
        if cfg_err.is_ok()
            && !cfg_out.trim().is_empty()
            && let Ok(mut cfgs) = serde_json::from_str::<Vec<ConfigFile>>(&cfg_out)
        {
            for cfg in &mut cfgs {
                cfg.is_global = is_under_dir(&cfg.path, &global_cfg_dir);
                let parent = Path::new(&cfg.path)
                    .parent()
                    .map(|p| p.to_string_lossy().into_owned())
                    .unwrap_or_default();
                cfg.in_folder = same_path(&parent, &clean_dir);
            }
            status.configs = cfgs;
        }

        populate_local_config_preview(&mut status);
        Ok(status)
    }

    /// Removes downloaded archives, temporary install leftovers, and clears mise cache
    /// without deleting any installed tool versions or configuration files.
    pub async fn clean_downloads(&self, emit: Option<EmitFn>) -> Result<(), String> {
        let log_line = |msg: String| {
            if let Some(ref cb) = emit {
                cb(msg);
            }
        };

        let doc = self.doctor(true).await?;

        let mut total_removed: usize = 0;
        let mut total_freed: u64 = 0;
        let mut all_warnings: Vec<String> = Vec::new();

        if let Some(data_dir) = doc
            .dirs
            .get("data")
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
        {
            let downloads_dir = Path::new(data_dir)
                .join("downloads")
                .to_string_lossy()
                .into_owned();
            log_line(format!("正在清理下载目录：{downloads_dir}"));
            let dl_stats = clean_dir_contents(&downloads_dir);
            total_removed += dl_stats.removed;
            total_freed += dl_stats.freed;
            all_warnings.extend(dl_stats.warnings);
            if dl_stats.removed > 0 {
                log_line(format!(
                    "已清理 downloads 目录：移除 {} 项，释放 {}",
                    dl_stats.removed,
                    format_bytes(dl_stats.freed)
                ));
            } else {
                log_line("downloads 目录无残留文件".to_string());
            }

            let installs_dir = Path::new(data_dir)
                .join("installs")
                .to_string_lossy()
                .into_owned();
            log_line(format!("正在检查安装目录临时残留：{installs_dir}"));
            let tmp_stats = clean_temp_entries(&installs_dir, 1);
            total_removed += tmp_stats.removed;
            total_freed += tmp_stats.freed;
            all_warnings.extend(tmp_stats.warnings);
            if tmp_stats.removed > 0 {
                log_line(format!(
                    "已清理安装临时残留：移除 {} 项，释放 {}",
                    tmp_stats.removed,
                    format_bytes(tmp_stats.freed)
                ));
            } else {
                log_line("未发现安装临时残留".to_string());
            }
        }

        let cache_dir = doc
            .dirs
            .get("cache")
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let mut cache_before: u64 = 0;
        if !cache_dir.is_empty() {
            cache_before = measure_path_bytes(Path::new(&cache_dir));
            log_line(format!(
                "正在清理缓存目录 ({cache_dir}，当前约 {})：$ mise cache clear",
                format_bytes(cache_before)
            ));
        } else {
            log_line("正在执行：$ mise cache clear".to_string());
        }

        if let Err(err) = self
            .run_streaming("", emit.clone(), &vec_str(&["cache", "clear"]))
            .await
        {
            return Err(format!("执行 mise cache clear 失败: {err}"));
        }

        if !cache_dir.is_empty() {
            let cache_after = measure_path_bytes(Path::new(&cache_dir));
            if cache_before > cache_after {
                let freed_cache = cache_before - cache_after;
                total_freed += freed_cache;
                log_line(format!(
                    "已清理 mise 缓存：释放 {}",
                    format_bytes(freed_cache)
                ));
            }
        }

        for w in all_warnings {
            log_line(format!("[提示] {w}"));
        }
        log_line(format!(
            "清理汇总：移除残留项 {total_removed} 个，累计释放约 {}（已安装工具与配置均未受影响）",
            format_bytes(total_freed)
        ));
        Ok(())
    }
}

fn populate_local_config_preview(status: &mut FolderStatus) {
    // Prefer a config reported by mise that resides directly inside the selected folder.
    for cfg in &status.configs {
        if cfg.in_folder && !cfg.is_global {
            status.local_config_path = cfg.path.clone();
            break;
        }
    }
    if status.local_config_path.is_empty() {
        const CANDIDATES: [&str; 5] = [
            "mise.toml",
            ".mise.toml",
            "mise.local.toml",
            ".mise.local.toml",
            ".tool-versions",
        ];
        for name in CANDIDATES {
            let p = Path::new(&status.dir).join(name);
            if p.is_file() {
                status.local_config_path = p.to_string_lossy().into_owned();
                break;
            }
        }
    }
    if !status.local_config_path.is_empty()
        && let Ok(mut data) = fs::read(&status.local_config_path)
    {
        if data.len() > 16 * 1024 {
            data.truncate(16 * 1024);
        }
        status.local_config_content = String::from_utf8_lossy(&data).into_owned();
    }
}

fn find_mise_binary() -> String {
    if let Ok(p) = which::which("mise") {
        return p.to_string_lossy().into_owned();
    }
    let home = user_home_dir();
    let local_app_data = std::env::var_os("LOCALAPPDATA")
        .filter(|v| !v.is_empty())
        .map(PathBuf::from);

    let mut candidates: Vec<PathBuf> = Vec::new();
    if let Some(ref h) = home {
        candidates.push(h.join(".local").join("bin").join("mise.exe"));
        candidates.push(h.join(".local").join("bin").join("mise"));
    }
    if let Some(ref lad) = local_app_data {
        candidates.push(lad.join("mise").join("mise.exe"));
    }
    if let Some(ref h) = home {
        candidates.push(h.join("scoop").join("shims").join("mise.exe"));
        candidates.push(h.join(".cargo").join("bin").join("mise.exe"));
    }
    candidates.push(PathBuf::from("/usr/local/bin/mise"));
    candidates.push(PathBuf::from("/opt/homebrew/bin/mise"));

    for c in candidates {
        if c.is_file() {
            return c.to_string_lossy().into_owned();
        }
    }
    "mise".to_string()
}

/// Parses the JSON map returned by `mise ls --json`.
pub fn parse_ls_json(raw: &str, global_config_dir: &str) -> Result<Vec<ToolVersion>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" {
        return Ok(Vec::new());
    }
    let map: HashMap<String, Vec<ToolVersion>> =
        serde_json::from_str(trimmed).map_err(|e| e.to_string())?;

    let mut out = Vec::new();
    for (tool, versions) in map {
        for mut v in versions {
            v.tool = tool.clone();
            if let Some(ref src) = v.source
                && is_under_dir(&src.path, global_config_dir)
            {
                v.is_global = true;
            }
            out.push(v);
        }
    }
    sort_tool_versions(&mut out);
    Ok(out)
}

fn sort_tool_versions(items: &mut [ToolVersion]) {
    items.sort_by(|a, b| {
        let cmp = a.tool.to_lowercase().cmp(&b.tool.to_lowercase());
        if cmp != Ordering::Equal {
            return cmp;
        }
        compare_version_desc(&a.version, &b.version)
    });
}

/// Parses `mise ls-remote --json` output (or plain line fallback) and reverses to newest-first.
pub fn parse_remote_versions(raw: &str) -> Result<Vec<RemoteVersion>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }

    if trimmed.starts_with('[')
        && let Ok(mut versions) = serde_json::from_str::<Vec<RemoteVersion>>(trimmed)
    {
        versions.reverse();
        return Ok(versions);
    }

    let mut versions: Vec<RemoteVersion> = trimmed
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .map(|v| RemoteVersion {
            version: v.to_string(),
            ..Default::default()
        })
        .collect();
    versions.reverse();
    Ok(versions)
}

/// Determines the config file path to write when switching versions in a folder.
pub fn resolve_folder_target_path(dir: &str, target_file: &str) -> String {
    let clean_dir = clean_path(dir);
    let tf = target_file.trim();
    match tf {
        "" | "auto" => {
            for name in ["mise.toml", ".mise.toml", ".tool-versions"] {
                let p = clean_dir.join(name);
                if p.is_file() {
                    return p.to_string_lossy().into_owned();
                }
            }
            clean_dir.join("mise.toml").to_string_lossy().into_owned()
        }
        "mise.toml" | ".mise.toml" | "mise.local.toml" | ".mise.local.toml" | ".tool-versions" => {
            clean_dir.join(tf).to_string_lossy().into_owned()
        }
        other => {
            let p = Path::new(other);
            if p.is_absolute() {
                clean_path_string(other)
            } else {
                let base = p
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| other.to_string());
                clean_dir.join(base).to_string_lossy().into_owned()
            }
        }
    }
}

/// Checks whether mise rejected a directory due to untrusted config.
pub fn is_untrusted_error(msg: &str) -> bool {
    let lower = msg.to_lowercase();
    lower.contains("untrusted") || lower.contains("mise trust")
}

fn tool_ver_key(tool: &str, version: &str) -> String {
    format!("{}@{version}", tool.to_lowercase())
}

/// Sorts semantic-like version strings in descending order.
pub fn compare_version_desc(a: &str, b: &str) -> Ordering {
    let pa = split_version_tokens(a);
    let pb = split_version_tokens(b);
    let n = pa.len().min(pb.len());
    for i in 0..n {
        if pa[i].is_num && pb[i].is_num {
            if pa[i].num != pb[i].num {
                return pb[i].num.cmp(&pa[i].num);
            }
            continue;
        }
        if pa[i].raw != pb[i].raw {
            return pb[i].raw.cmp(pa[i].raw);
        }
    }
    pb.len().cmp(&pa.len())
}

struct VerToken<'a> {
    is_num: bool,
    num: u128,
    raw: &'a str,
}

fn split_version_tokens(v: &str) -> Vec<VerToken<'_>> {
    v.split(['.', '-', '_', '+'])
        .filter(|p| !p.is_empty())
        .map(|p| {
            let is_num = p.bytes().all(|b| b.is_ascii_digit());
            let num = if is_num {
                p.parse::<u128>().unwrap_or(0)
            } else {
                0
            };
            VerToken {
                is_num,
                num,
                raw: p,
            }
        })
        .collect()
}

fn vec_str(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

/// Parses `mise outdated --json` output into a sorted list of outdated tools.
pub fn parse_outdated_json(raw: &str) -> Result<Vec<OutdatedTool>, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed == "{}" || trimmed == "[]" {
        return Ok(Vec::new());
    }

    #[derive(Deserialize)]
    struct RawOutdated {
        #[serde(default, deserialize_with = "deserialize_null_default")]
        name: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        requested: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        current: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        latest: String,
        #[serde(default, deserialize_with = "deserialize_null_default")]
        bump: String,
    }

    let map: HashMap<String, RawOutdated> =
        serde_json::from_str(trimmed).map_err(|e| format!("解析 outdated JSON 失败: {e}"))?;

    let mut out: Vec<OutdatedTool> = map
        .into_iter()
        .filter_map(|(key, item)| {
            let tool = if item.name.is_empty() { key } else { item.name };
            if tool.is_empty() || item.latest.is_empty() || item.latest == item.current {
                return None;
            }
            Some(OutdatedTool {
                tool,
                requested: item.requested,
                current: item.current,
                latest: item.latest,
                bump: item.bump,
            })
        })
        .collect();
    out.sort_by_key(|a| a.tool.to_lowercase());
    Ok(out)
}

/// Re-exports for convenience in callers/tests.
pub fn strip_mise_ansi(s: &str) -> String {
    strip_ansi(s)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_parse_outdated_json() {
        let raw = r#"{
            "node": {
                "name": "node",
                "requested": "20",
                "current": "20.18.0",
                "latest": "22.14.0",
                "bump": "22"
            },
            "go": {
                "name": "go",
                "requested": "1.26",
                "current": "1.26.10",
                "latest": "1.26.10",
                "bump": null
            }
        }"#;
        let items = parse_outdated_json(raw).unwrap();
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].tool, "node");
        assert_eq!(items[0].current, "20.18.0");
        assert_eq!(items[0].latest, "22.14.0");
        assert_eq!(items[0].bump, "22");
        assert!(parse_outdated_json("{}").unwrap().is_empty());
    }

    #[test]
    fn test_parse_ls_json() {
        let global_dir = r"C:\Users\Demo\.config\mise";
        let raw = r#"{
            "node": [
                {
                    "version": "20.18.0",
                    "requested_version": "20",
                    "install_path": "C:\\Users\\Demo\\AppData\\Local\\mise\\installs\\node\\20.18.0",
                    "source": {"type": "mise.toml", "path": "C:\\Users\\Demo\\.config\\mise\\config.toml"},
                    "installed": true,
                    "active": true
                },
                {
                    "version": "22.12.0",
                    "requested_version": "22",
                    "install_path": "C:\\Users\\Demo\\AppData\\Local\\mise\\installs\\node\\22.12.0",
                    "source": {"type": "mise.toml", "path": "D:\\Workspace\\app\\mise.toml"},
                    "installed": false,
                    "active": false
                }
            ],
            "go": [
                {
                    "version": "1.24.2",
                    "requested_version": "1.24",
                    "installed": true,
                    "active": true
                }
            ]
        }"#;

        let items = parse_ls_json(raw, global_dir).unwrap();
        assert_eq!(items.len(), 3);
        // Sorted alphabetically by tool ("go" before "node"), then descending version.
        assert_eq!(items[0].tool, "go");
        assert_eq!(items[1].tool, "node");
        assert_eq!(items[1].version, "22.12.0");
        assert!(
            !items[1].is_global,
            "project mise.toml should not be flagged as global"
        );
        assert!(
            items[2].is_global,
            "global config.toml should be flagged as global"
        );
    }

    #[test]
    fn test_parse_remote_versions() {
        let raw = r#"[{"version":"20.0.0","created_at":"2023-04-18T00:00:00Z"},{"version":"22.14.0","created_at":"2025-02-11T00:00:00Z"}]"#;
        let vers = parse_remote_versions(raw).unwrap();
        assert_eq!(vers.len(), 2);
        assert_eq!(vers[0].version, "22.14.0");
        assert_eq!(vers[1].version, "20.0.0");

        let plain = "1.22.0\n1.23.0\n1.24.0\n";
        let plain_vers = parse_remote_versions(plain).unwrap();
        assert_eq!(plain_vers.len(), 3);
        assert_eq!(plain_vers[0].version, "1.24.0");
    }

    #[test]
    fn test_resolve_folder_target_path() {
        let tmp = TempDir::new().unwrap();
        let tmp_str = tmp.path().to_string_lossy().into_owned();

        // Default creates mise.toml when none exists.
        let got = resolve_folder_target_path(&tmp_str, "auto");
        let want = tmp.path().join("mise.toml").to_string_lossy().into_owned();
        assert_eq!(got, want);

        // Prefers existing .tool-versions when auto is chosen.
        let tv = tmp.path().join(".tool-versions");
        fs::write(&tv, "node 22\n").unwrap();
        let got = resolve_folder_target_path(&tmp_str, "auto");
        assert_eq!(got, tv.to_string_lossy());

        // Explicit mise.local.toml overrides auto detection.
        let got = resolve_folder_target_path(&tmp_str, "mise.local.toml");
        assert_eq!(got, tmp.path().join("mise.local.toml").to_string_lossy());
    }

    #[test]
    fn test_validate_arg_and_strip_ansi() {
        assert!(validate_arg("工具", "--global").is_err());
        assert!(validate_arg("工具", "aqua:jqlang/jq").is_ok());
        assert_eq!(
            strip_mise_ansi("\x1b[32mnode@22.0.0\x1b[0m installed"),
            "node@22.0.0 installed"
        );
    }

    #[test]
    fn test_clean_dir_contents_and_temp_entries() {
        let root = TempDir::new().unwrap();

        // 1. downloads directory cleanup removes archives and subdirs while preserving downloads itself.
        let downloads_dir = root.path().join("downloads");
        let node_dl_dir = downloads_dir.join("node").join("22.14.0");
        fs::create_dir_all(&node_dl_dir).unwrap();
        let payload = b"installer-archive-bytes";
        fs::write(node_dl_dir.join("node.zip"), payload).unwrap();
        fs::create_dir_all(downloads_dir.join("go")).unwrap();

        let stats = clean_dir_contents(&downloads_dir.to_string_lossy());
        assert!(stats.warnings.is_empty());
        assert_eq!(stats.removed, 2);
        assert_eq!(stats.freed, payload.len() as u64);
        assert!(downloads_dir.is_dir());
        assert_eq!(fs::read_dir(&downloads_dir).unwrap().count(), 0);

        // 2. installs directory temp cleanup removes only explicit temp/incomplete leftovers.
        let installs_dir = root.path().join("installs");
        let keep_version_dir = installs_dir.join("node").join("22.14.0");
        fs::create_dir_all(&keep_version_dir).unwrap();
        let keep_files = vec![
            installs_dir.join(".mise-installs.toml"),
            installs_dir.join("node").join(".mise.backend.toml"),
            keep_version_dir.join("node.exe"),
        ];
        for p in &keep_files {
            fs::write(p, b"keep").unwrap();
        }
        let tmp_dir = installs_dir.join("node").join(".tmp-extract");
        fs::create_dir_all(&tmp_dir).unwrap();
        fs::write(tmp_dir.join("part.bin"), b"12345").unwrap();
        fs::write(installs_dir.join(".incomplete-go"), b"123").unwrap();

        let tmp_stats = clean_temp_entries(&installs_dir.to_string_lossy(), 1);
        assert!(tmp_stats.warnings.is_empty());
        assert_eq!(tmp_stats.removed, 2);
        assert_eq!(tmp_stats.freed, 8);
        for p in &keep_files {
            assert!(p.exists(), "expected {} to remain untouched", p.display());
        }
    }
}
