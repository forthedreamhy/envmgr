use std::path::Path;
use std::process::Command;

use crate::util::clean_path;

const ALLOWED_CONFIG_FILES: &[&str] = &[
    "mise.toml",
    ".mise.toml",
    "mise.local.toml",
    ".mise.local.toml",
    ".tool-versions",
    ".python-version",
    "config.toml",
    "envmgr-config.json",
    "pyproject.toml",
];

/// Opens a directory in the OS native file manager (`explorer.exe` / `open` / `xdg-open`).
pub fn open_in_file_manager(dir: &str) -> Result<(), String> {
    let clean = clean_path(dir);
    open_path_with_os(&clean)
}

/// Validates that `path` points to a recognized config filename (never arbitrary executables).
pub fn is_allowed_config_file(path: &Path) -> bool {
    let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
        return false;
    };
    ALLOWED_CONFIG_FILES
        .iter()
        .any(|&allowed| name.eq_ignore_ascii_case(allowed))
}

/// Opens a recognized local configuration file in the OS default editor/application.
pub fn open_config_file(raw_path: &str) -> Result<(), String> {
    let trimmed = raw_path.trim();
    if trimmed.is_empty() {
        return Err("文件路径不能为空".to_string());
    }
    let clean = clean_path(trimmed);
    if !is_allowed_config_file(&clean) {
        return Err("仅支持打开受支持的配置文件（mise.toml / config.toml / .tool-versions / .python-version / envmgr-config.json）".to_string());
    }
    if !clean.is_file() {
        return Err("配置文件不存在".to_string());
    }
    open_path_with_os(&clean)
}

fn open_path_with_os(path: &Path) -> Result<(), String> {
    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(path)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

/// Validates that `url` is a safe external HTTP(S) URL.
pub fn is_valid_external_http_url(url: &str) -> bool {
    let trimmed = url.trim();
    if trimmed.is_empty() || trimmed.contains(['\r', '\n', '\0']) {
        return false;
    }
    trimmed.starts_with("https://") || trimmed.starts_with("http://")
}

/// Opens an external HTTP(S) URL in the OS default web browser.
pub fn open_external_url(url: &str) -> Result<(), String> {
    let trimmed = url.trim();
    if !is_valid_external_http_url(trimmed) {
        return Err("仅支持打开 http/https 外部链接".to_string());
    }

    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .arg(trimmed)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(trimmed)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_is_valid_external_http_url() {
        assert!(is_valid_external_http_url(
            "https://github.com/forthedreamhy/envmgr"
        ));
        assert!(is_valid_external_http_url("http://example.com"));
        assert!(!is_valid_external_http_url(""));
        assert!(!is_valid_external_http_url("javascript:alert(1)"));
        assert!(!is_valid_external_http_url("file:///C:/Windows/win.ini"));
        assert!(!is_valid_external_http_url("https://example.com\nfoo"));
    }

    #[test]
    fn test_is_allowed_config_file() {
        assert!(is_allowed_config_file(Path::new("/tmp/project/mise.toml")));
        assert!(is_allowed_config_file(Path::new(
            "/home/demo/.config/mise/config.toml"
        )));
        #[cfg(windows)]
        assert!(is_allowed_config_file(Path::new(
            r"C:\Users\Demo\.config\mise\config.toml"
        )));
        assert!(is_allowed_config_file(Path::new("/tmp/.tool-versions")));
        assert!(is_allowed_config_file(Path::new("/tmp/.python-version")));
        assert!(is_allowed_config_file(Path::new("/tmp/envmgr-config.json")));
        assert!(is_allowed_config_file(Path::new("/tmp/pyproject.toml")));
        assert!(!is_allowed_config_file(Path::new("/tmp/evil.exe")));
        assert!(!is_allowed_config_file(Path::new("/tmp/script.bat")));
    }
}
