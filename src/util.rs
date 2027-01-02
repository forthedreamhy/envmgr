use std::path::{Component, Path, PathBuf};
use std::process::Stdio;
use std::sync::{Arc, OnceLock};

use regex::Regex;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::process::Command as TokioCommand;

pub type EmitFn = Arc<dyn Fn(String) + Send + Sync>;

fn ansi_regex() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"\x1b\[[0-9;?]*[ -/]*[@-~]").expect("valid ANSI regex"))
}

/// Removes terminal ANSI escape sequences.
pub fn strip_ansi(s: &str) -> String {
    ansi_regex().replace_all(s, "").into_owned()
}

/// Prevents empty values or CLI flag injection.
pub fn validate_arg(name: &str, val: &str) -> Result<(), String> {
    let v = val.trim();
    if v.is_empty() {
        return Err(format!("{name} 不能为空"));
    }
    if v.starts_with('-') {
        return Err(format!("{name} 不能以 '-' 开头"));
    }
    if v.contains(['\r', '\n', '\0']) {
        return Err(format!("{name} 包含非法字符"));
    }
    Ok(())
}

/// Returns the current user's home directory.
pub fn user_home_dir() -> Option<PathBuf> {
    #[cfg(windows)]
    {
        std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
    #[cfg(not(windows))]
    {
        std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .filter(|v| !v.is_empty())
            .map(PathBuf::from)
    }
}

/// Strips Windows extended-length verbatim path prefixes (`\\?\D:\...` -> `D:\...`,
/// `\\?\UNC\server\share` -> `\\server\share`) so UI and OS shell commands receive normal paths.
pub fn strip_windows_verbatim_prefix(p: &str) -> String {
    if let Some(unc) = p.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    if let Some(rest) = p.strip_prefix(r"\\?\") {
        let bytes = rest.as_bytes();
        if bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':' {
            return rest.to_string();
        }
    }
    p.to_string()
}

/// Lexically cleans a path string, approximating Go's `filepath.Clean`.
pub fn clean_path(raw: &str) -> PathBuf {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return PathBuf::from(".");
    }

    let normalized = strip_windows_verbatim_prefix(trimmed);
    let path = Path::new(&normalized);
    let mut out = PathBuf::new();
    let mut has_root = false;
    let mut normal_depth: usize = 0;

    for comp in path.components() {
        match comp {
            Component::Prefix(p) => {
                out.push(p.as_os_str());
            }
            Component::RootDir => {
                out.push(comp.as_os_str());
                has_root = true;
            }
            Component::CurDir => {}
            Component::ParentDir => {
                if normal_depth > 0 {
                    out.pop();
                    normal_depth -= 1;
                } else if !has_root {
                    out.push("..");
                }
            }
            Component::Normal(seg) => {
                out.push(seg);
                normal_depth += 1;
            }
        }
    }

    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

/// Lexically cleans a path string and returns it as UTF-8.
pub fn clean_path_string(raw: &str) -> String {
    clean_path(raw).to_string_lossy().into_owned()
}

/// Extracts the base file or directory name of a path string.
pub fn base_name_str(path: &str) -> String {
    let trimmed = path.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    let p = Path::new(trimmed);
    if let Some(name) = p.file_name() {
        let s = name.to_string_lossy();
        if !s.is_empty() && s != "." {
            return s.into_owned();
        }
    }
    trimmed.to_string()
}

fn looks_like_windows_path(p: &str) -> bool {
    let bytes = p.as_bytes();
    (bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':') || p.contains('\\')
}

/// Normalizes a path string for cross-platform directory/path comparison.
pub fn normalize_path_for_compare(p: &str) -> String {
    let trimmed = p.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let is_win = cfg!(windows) || looks_like_windows_path(trimmed);
    let slash = trimmed.replace('\\', "/");

    let mut parts: Vec<&str> = Vec::new();
    let is_abs_unix = slash.starts_with('/');
    let mut prefix: Option<String> = None;

    let rest = if slash.len() >= 2
        && slash.as_bytes()[0].is_ascii_alphabetic()
        && slash.as_bytes()[1] == b':'
    {
        prefix = Some(slash[..2].to_string());
        slash[2..].trim_start_matches('/')
    } else {
        slash.as_str()
    };

    for seg in rest.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                if let Some(&last) = parts.last() {
                    if last != ".." {
                        parts.pop();
                    } else {
                        parts.push("..");
                    }
                } else if !is_abs_unix && prefix.is_none() {
                    parts.push("..");
                }
            }
            other => parts.push(other),
        }
    }

    let mut res = if let Some(pref) = prefix {
        if parts.is_empty() {
            format!("{pref}/")
        } else {
            format!("{pref}/{}", parts.join("/"))
        }
    } else if is_abs_unix {
        if parts.is_empty() {
            "/".to_string()
        } else {
            format!("/{}", parts.join("/"))
        }
    } else if parts.is_empty() {
        ".".to_string()
    } else {
        parts.join("/")
    };

    if is_win {
        res = res.to_lowercase();
    }
    res
}

/// Compares two paths for equality (case-insensitive on Windows).
pub fn same_path(a: &str, b: &str) -> bool {
    if a.trim().is_empty() || b.trim().is_empty() {
        return false;
    }
    normalize_path_for_compare(a) == normalize_path_for_compare(b)
}

/// Checks whether `file_path` is equal to or resides inside `dir`.
pub fn is_under_dir(file_path: &str, dir: &str) -> bool {
    if file_path.trim().is_empty() || dir.trim().is_empty() {
        return false;
    }
    let fp = normalize_path_for_compare(file_path);
    let mut dp = normalize_path_for_compare(dir);
    if fp == dp {
        return true;
    }
    if !dp.ends_with('/') {
        dp.push('/');
    }
    fp.starts_with(&dp)
}

/// Returns the first non-empty string slice.
pub fn first_non_empty<'a>(vals: &[&'a str]) -> &'a str {
    for &v in vals {
        if !v.is_empty() {
            return v;
        }
    }
    ""
}

/// Formats a command invocation for display in the task log drawer.
pub fn format_cmd(program: &str, args: &[String]) -> String {
    let mut quoted = Vec::with_capacity(args.len() + 1);
    quoted.push(program.to_string());
    for a in args {
        if a.contains([' ', '\t', '"']) {
            quoted.push(format!("{a:?}"));
        } else {
            quoted.push(a.clone());
        }
    }
    quoted.join(" ")
}

/// Configures a `tokio::process::Command` to hide console windows on Windows.
#[cfg(windows)]
pub fn configure_tokio_command(cmd: &mut TokioCommand) {
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn configure_tokio_command(_cmd: &mut TokioCommand) {}

/// Configures a `std::process::Command` to hide console windows on Windows.
#[cfg(windows)]
pub fn configure_std_command(cmd: &mut std::process::Command) {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    cmd.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
pub fn configure_std_command(_cmd: &mut std::process::Command) {}

/// Executes a command and returns `(stdout, stderr, status_result)` with ANSI sequences stripped.
pub async fn run_command_capture(
    binary: &str,
    dir: &str,
    extra_env: &[(&str, &str)],
    args: &[String],
) -> (String, String, Result<(), String>) {
    let mut cmd = TokioCommand::new(binary);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !dir.is_empty() {
        cmd.current_dir(dir);
    }
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    configure_tokio_command(&mut cmd);

    match cmd.output().await {
        Ok(output) => {
            let stdout = strip_ansi(&String::from_utf8_lossy(&output.stdout));
            let stderr = strip_ansi(&String::from_utf8_lossy(&output.stderr));
            if output.status.success() {
                (stdout, stderr, Ok(()))
            } else {
                let code_desc = match output.status.code() {
                    Some(c) => format!("exit status {c}"),
                    None => "terminated by signal".to_string(),
                };
                (stdout, stderr, Err(code_desc))
            }
        }
        Err(err) => (String::new(), String::new(), Err(err.to_string())),
    }
}

/// Executes a command and streams stdout/stderr lines split on `\n` or `\r` in real time.
/// On non-zero exit, appends up to the last 3 stderr lines to the returned error message.
pub async fn run_command_streaming(
    binary: &str,
    dir: &str,
    extra_env: &[(&str, &str)],
    args: &[String],
    on_line: Option<EmitFn>,
) -> Result<(), String> {
    use std::collections::VecDeque;
    use std::sync::Mutex;

    let mut cmd = TokioCommand::new(binary);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if !dir.is_empty() {
        cmd.current_dir(dir);
    }
    for &(k, v) in extra_env {
        cmd.env(k, v);
    }
    configure_tokio_command(&mut cmd);

    let mut child = cmd.spawn().map_err(|e| e.to_string())?;
    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let out_cb = on_line.clone();
    let stdout_task = tokio::spawn(async move {
        if let Some(reader) = stdout {
            drain_lines_or_cr(reader, out_cb, None).await;
        }
    });

    let stderr_tail: Arc<Mutex<VecDeque<String>>> =
        Arc::new(Mutex::new(VecDeque::with_capacity(4)));
    let err_cb = on_line;
    let tail_clone = Arc::clone(&stderr_tail);
    let stderr_task = tokio::spawn(async move {
        if let Some(reader) = stderr {
            drain_lines_or_cr(reader, err_cb, Some(tail_clone)).await;
        }
    });

    let status = child.wait().await.map_err(|e| e.to_string())?;
    let _ = stdout_task.await;
    let _ = stderr_task.await;

    if status.success() {
        Ok(())
    } else {
        let code_desc = match status.code() {
            Some(c) => format!("exit status {c}"),
            None => "terminated by signal".to_string(),
        };
        let tail: Vec<String> = stderr_tail
            .lock()
            .map(|q| q.iter().cloned().collect())
            .unwrap_or_default();
        if tail.is_empty() {
            Err(code_desc)
        } else {
            Err(format!("{code_desc}: {}", tail.join(" | ")))
        }
    }
}

async fn drain_lines_or_cr<R: AsyncRead + Unpin>(
    mut reader: R,
    on_line: Option<EmitFn>,
    tail_sink: Option<Arc<std::sync::Mutex<std::collections::VecDeque<String>>>>,
) {
    const MAX_LINE_BYTES: usize = 1024 * 1024;
    let mut chunk = [0u8; 8192];
    let mut pending: Vec<u8> = Vec::with_capacity(4096);

    loop {
        match reader.read(&mut chunk).await {
            Ok(0) => break,
            Ok(n) => {
                for &b in &chunk[..n] {
                    if b == b'\n' || b == b'\r' {
                        emit_buffer(&mut pending, &on_line, &tail_sink);
                    } else if pending.len() < MAX_LINE_BYTES {
                        pending.push(b);
                    }
                }
            }
            Err(_) => break,
        }
    }
    emit_buffer(&mut pending, &on_line, &tail_sink);
}

fn emit_buffer(
    buf: &mut Vec<u8>,
    on_line: &Option<EmitFn>,
    tail_sink: &Option<Arc<std::sync::Mutex<std::collections::VecDeque<String>>>>,
) {
    if buf.is_empty() {
        return;
    }
    let raw = String::from_utf8_lossy(buf);
    let cleaned = strip_ansi(&raw);
    let trimmed = cleaned.trim();
    if !trimmed.is_empty() {
        if let Some(sink) = tail_sink
            && let Ok(mut guard) = sink.lock()
        {
            if guard.len() >= 3 {
                guard.pop_front();
            }
            guard.push_back(trimmed.to_string());
        }
        if let Some(cb) = on_line {
            cb(trimmed.to_string());
        }
    }
    buf.clear();
}
