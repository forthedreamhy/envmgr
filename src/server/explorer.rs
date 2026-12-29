use std::process::Command;

use crate::util::clean_path;

/// Opens a directory in the OS native file manager (`explorer.exe` / `open` / `xdg-open`).
pub fn open_in_file_manager(dir: &str) -> Result<(), String> {
    let clean = clean_path(dir);

    #[cfg(windows)]
    {
        Command::new("explorer.exe")
            .arg(&clean)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(target_os = "macos")]
    {
        Command::new("open")
            .arg(&clean)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }

    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        Command::new("xdg-open")
            .arg(&clean)
            .spawn()
            .map(|_| ())
            .map_err(|e| e.to_string())
    }
}
