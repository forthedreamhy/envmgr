use std::fs;
use std::path::Path;

use crate::util::clean_path;

#[derive(Debug, Default, Clone)]
pub struct CleanStats {
    pub removed: usize,
    pub freed: u64,
    pub warnings: Vec<String>,
}

/// Removes all files and subdirectories directly inside `dir` while keeping `dir` itself.
/// Never follows symlinks when computing sizes or removing entries.
pub fn clean_dir_contents(dir: &str) -> CleanStats {
    let mut stats = CleanStats::default();
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return stats;
    }
    let clean_dir = clean_path(trimmed);
    let clean_str = clean_dir.to_string_lossy();
    if clean_str.is_empty() || clean_str == "." {
        return stats;
    }

    let Ok(meta) = fs::symlink_metadata(&clean_dir) else {
        return stats;
    };
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return stats;
    }

    let entries = match fs::read_dir(&clean_dir) {
        Ok(e) => e,
        Err(err) => {
            stats
                .warnings
                .push(format!("读取目录 {} 失败: {}", clean_dir.display(), err));
            return stats;
        }
    };

    for entry in entries.flatten() {
        let target = entry.path();
        let size = measure_path_bytes(&target);
        if let Err(err) = remove_path_all(&target) {
            stats
                .warnings
                .push(format!("跳过无法删除项 {}: {}", target.display(), err));
            continue;
        }
        stats.removed += 1;
        stats.freed += size;
    }

    stats
}

/// Removes explicit temporary or incomplete installation leftovers inside `dir`
/// up to `max_depth` subdirectories deep (0 = direct children of `dir`, 1 = children of tool subdirs).
pub fn clean_temp_entries(dir: &str, max_depth: usize) -> CleanStats {
    let mut stats = CleanStats::default();
    let trimmed = dir.trim();
    if trimmed.is_empty() {
        return stats;
    }
    let clean_dir = clean_path(trimmed);
    let clean_str = clean_dir.to_string_lossy();
    if clean_str.is_empty() || clean_str == "." {
        return stats;
    }

    let Ok(meta) = fs::symlink_metadata(&clean_dir) else {
        return stats;
    };
    if !meta.is_dir() || meta.file_type().is_symlink() {
        return stats;
    }

    scan_temp_entries(&clean_dir, 0, max_depth, &mut stats);
    stats
}

fn scan_temp_entries(cur: &Path, depth: usize, max_depth: usize, stats: &mut CleanStats) {
    let entries = match fs::read_dir(cur) {
        Ok(e) => e,
        Err(err) => {
            stats
                .warnings
                .push(format!("扫描目录 {} 失败: {}", cur.display(), err));
            return;
        }
    };

    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().into_owned();
        let target = entry.path();
        let Ok(info) = fs::symlink_metadata(&target) else {
            continue;
        };

        if is_temp_leftover_name(&name) {
            let size = measure_path_bytes(&target);
            if let Err(err) = remove_path_all(&target) {
                stats.warnings.push(format!(
                    "跳过无法删除的临时残留 {}: {}",
                    target.display(),
                    err
                ));
                continue;
            }
            stats.removed += 1;
            stats.freed += size;
            continue;
        }

        if depth < max_depth
            && info.is_dir()
            && !info.file_type().is_symlink()
            && !name.starts_with('.')
        {
            scan_temp_entries(&target, depth + 1, max_depth, stats);
        }
    }
}

pub fn is_temp_leftover_name(name: &str) -> bool {
    let low = name.trim().to_ascii_lowercase();
    if low.is_empty() {
        return false;
    }
    low.starts_with(".tmp")
        || low.starts_with(".incomplete")
        || low.ends_with(".tmp")
        || low.ends_with(".partial")
        || low.ends_with(".download")
}

/// Removes a file, symlink, or directory tree without following symlinks.
fn remove_path_all(target: &Path) -> std::io::Result<()> {
    let meta = fs::symlink_metadata(target)?;
    if meta.file_type().is_symlink() {
        // On Windows, a directory symlink might require remove_dir; try remove_file then remove_dir.
        fs::remove_file(target).or_else(|_| fs::remove_dir(target))
    } else if meta.is_dir() {
        fs::remove_dir_all(target)
    } else {
        fs::remove_file(target)
    }
}

/// Computes total file size in bytes under `root` without following symlinks.
pub fn measure_path_bytes(root: &Path) -> u64 {
    let Ok(info) = fs::symlink_metadata(root) else {
        return 0;
    };
    if info.file_type().is_symlink() {
        return 0;
    }
    if !info.is_dir() {
        return info.len();
    }
    let mut total: u64 = 0;
    let mut stack = vec![root.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let p = entry.path();
            let Ok(meta) = fs::symlink_metadata(&p) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                stack.push(p);
            } else {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

/// Formats a byte count into a human-readable string matching the Go version (`0 B`, `12.3 MB`, etc.).
pub fn format_bytes(n: u64) -> String {
    if n == 0 {
        return "0 B".to_string();
    }
    const UNIT: u64 = 1024;
    if n < UNIT {
        return format!("{n} B");
    }
    let mut div = UNIT;
    let mut exp = 0usize;
    let mut v = n / UNIT;
    while v >= UNIT && exp < 4 {
        div *= UNIT;
        exp += 1;
        v /= UNIT;
    }
    const UNITS: [&str; 5] = ["KB", "MB", "GB", "TB", "PB"];
    format!("{:.1} {}", (n as f64) / (div as f64), UNITS[exp])
}
