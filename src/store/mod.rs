use std::cmp::Ordering;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::RwLock;
use std::sync::atomic::{AtomicU64, Ordering as AtomicOrdering};

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::util::{base_name_str, clean_path, clean_path_string, strip_windows_verbatim_prefix};

const MAX_RECENT_FOLDERS: usize = 20;
pub const CONFIG_FILE_NAME: &str = "envmgr-config.json";
static TMP_SAVE_SEQ: AtomicU64 = AtomicU64::new(0);

/// Persisted desktop window dimensions and maximized state.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct WindowState {
    pub width: f64,
    pub height: f64,
    #[serde(default)]
    pub maximized: bool,
}

/// Represents a remembered project directory.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct FolderEntry {
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default = "Utc::now")]
    pub last_opened: DateTime<Utc>,
}

/// Persisted user state for envmgr.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct State {
    #[serde(default)]
    pub last_folder: String,
    #[serde(default)]
    pub recent_folders: Vec<FolderEntry>,
    #[serde(default)]
    pub favorite_tools: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub window: Option<WindowState>,
}

/// Persists UI state to `envmgr-config.json` next to the executable using atomic file replacement.
pub struct Store {
    path: String,
    data: RwLock<State>,
}

impl Store {
    /// Opens `envmgr-config.json` in the executable's directory, creating it on first startup.
    pub fn new_default() -> Self {
        Self::new_in_dir(&executable_dir())
    }

    /// Opens (or initializes on first run) `envmgr-config.json` inside `dir`.
    pub fn new_in_dir(dir: &str) -> Self {
        let mut clean_dir = clean_path(dir);
        if clean_dir.as_os_str().is_empty() || clean_dir == Path::new(".") {
            clean_dir = PathBuf::from(".");
        }
        if let Ok(abs) = std::path::absolute(&clean_dir) {
            clean_dir = abs;
        }
        let cfg_path = clean_dir.join(CONFIG_FILE_NAME);
        let cfg_str = strip_windows_verbatim_prefix(&cfg_path.to_string_lossy());
        let store = Self::new(&cfg_str);
        if !cfg_path.exists() {
            let guard = store.data.write().expect("store write lock");
            store.save_locked(&guard);
        }
        store
    }

    /// Opens a state store at a specific JSON file path.
    pub fn new(path: &str) -> Self {
        let clean = clean_path_string(path);
        let initial = load_from_disk(&clean);
        Self {
            path: clean,
            data: RwLock::new(initial),
        }
    }

    /// Returns the full path of `envmgr-config.json`.
    pub fn path(&self) -> String {
        self.path.clone()
    }

    /// Returns a safe copy of current persisted state.
    pub fn snapshot(&self) -> State {
        self.data.read().expect("store read lock").clone()
    }

    /// Returns the persisted desktop window size/maximized state, if saved.
    pub fn window_state(&self) -> Option<WindowState> {
        self.data.read().expect("store read lock").window
    }

    /// Persists desktop window dimensions and maximized state.
    pub fn save_window_state(&self, win: WindowState) {
        if !win.width.is_finite()
            || !win.height.is_finite()
            || win.width < 320.0
            || win.height < 240.0
        {
            return;
        }
        let mut data = self.data.write().expect("store write lock");
        data.window = Some(win);
        self.save_locked(&data);
    }

    /// Adds or removes a tool from favorites (most recently favorited first).
    pub fn toggle_favorite_tool(&self, tool: &str) -> State {
        let clean = tool.trim();
        if clean.is_empty() {
            return self.snapshot();
        }
        let mut data = self.data.write().expect("store write lock");
        let mut found = false;
        let mut next = Vec::with_capacity(data.favorite_tools.len() + 1);
        for existing in &data.favorite_tools {
            if existing.eq_ignore_ascii_case(clean) {
                found = true;
                continue;
            }
            next.push(existing.clone());
        }
        if !found {
            next.insert(0, clean.to_string());
        }
        data.favorite_tools = next;
        self.save_locked(&data);
        data.clone()
    }

    /// Marks a folder as the active and most recently used directory.
    pub fn record_folder(&self, dir: &str) -> State {
        let clean = clean_path_string(dir);
        if clean.is_empty() || clean == "." {
            return self.snapshot();
        }

        let mut data = self.data.write().expect("store write lock");
        data.last_folder = clean.clone();

        let mut pinned = false;
        let mut filtered = Vec::with_capacity(data.recent_folders.len() + 1);
        for entry in &data.recent_folders {
            if same_folder(&entry.path, &clean) {
                pinned = entry.pinned;
                continue;
            }
            filtered.push(entry.clone());
        }

        let mut name = base_name_str(&clean);
        if name.is_empty() || name == "." || name == std::path::MAIN_SEPARATOR_STR {
            name = clean.clone();
        }

        let entry = FolderEntry {
            path: clean,
            name,
            pinned,
            last_opened: Utc::now(),
        };
        filtered.insert(0, entry);
        sort_folders(&mut filtered);
        if filtered.len() > MAX_RECENT_FOLDERS {
            filtered.truncate(MAX_RECENT_FOLDERS);
        }
        data.recent_folders = filtered;
        self.save_locked(&data);
        data.clone()
    }

    /// Toggles the pinned status of a folder in recent history.
    pub fn toggle_pin(&self, dir: &str) -> State {
        let clean = clean_path_string(dir);
        let mut data = self.data.write().expect("store write lock");
        for entry in &mut data.recent_folders {
            if same_folder(&entry.path, &clean) {
                entry.pinned = !entry.pinned;
                break;
            }
        }
        sort_folders(&mut data.recent_folders);
        self.save_locked(&data);
        data.clone()
    }

    /// Deletes a folder from recent history.
    pub fn remove_folder(&self, dir: &str) -> State {
        let clean = clean_path_string(dir);
        let mut data = self.data.write().expect("store write lock");
        let filtered: Vec<FolderEntry> = data
            .recent_folders
            .iter()
            .filter(|entry| !same_folder(&entry.path, &clean))
            .cloned()
            .collect();
        data.recent_folders = filtered;
        if same_folder(&data.last_folder, &clean) {
            data.last_folder = data
                .recent_folders
                .first()
                .map(|e| e.path.clone())
                .unwrap_or_default();
        }
        self.save_locked(&data);
        data.clone()
    }

    /// Writes configuration atomically via sibling temp file + rename.
    fn save_locked(&self, state: &State) {
        let path = Path::new(&self.path);
        let parent = path
            .parent()
            .filter(|p| !p.as_os_str().is_empty())
            .unwrap_or_else(|| Path::new("."));
        if fs::create_dir_all(parent).is_err() {
            return;
        }
        let Ok(mut json) = serde_json::to_string_pretty(state) else {
            return;
        };
        json.push('\n');

        let seq = TMP_SAVE_SEQ.fetch_add(1, AtomicOrdering::Relaxed);
        let file_name = path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| CONFIG_FILE_NAME.to_string());
        let tmp_path = parent.join(format!(".{file_name}.tmp.{}.{seq}", std::process::id()));

        if fs::write(&tmp_path, &json).is_err() {
            let _ = fs::remove_file(&tmp_path);
            return;
        }

        if fs::rename(&tmp_path, path).is_err() {
            // Fallback for filesystems where rename over existing file fails.
            let _ = fs::write(path, &json);
            let _ = fs::remove_file(&tmp_path);
        }
    }
}

fn load_from_disk(path: &str) -> State {
    match fs::read_to_string(path) {
        Ok(raw) => serde_json::from_str::<State>(&raw).unwrap_or_default(),
        Err(_) => State::default(),
    }
}

fn executable_dir() -> String {
    if let Ok(exe) = std::env::current_exe() {
        let resolved = fs::canonicalize(&exe).unwrap_or(exe);
        if let Some(parent) = resolved.parent() {
            let s = strip_windows_verbatim_prefix(&parent.to_string_lossy());
            if !s.trim().is_empty() {
                return s;
            }
        }
    }
    if let Ok(wd) = std::env::current_dir() {
        let s = strip_windows_verbatim_prefix(&wd.to_string_lossy());
        if !s.trim().is_empty() {
            return s;
        }
    }
    ".".to_string()
}

fn sort_folders(items: &mut [FolderEntry]) {
    items.sort_by(|a, b| {
        if a.pinned != b.pinned {
            return if a.pinned {
                Ordering::Less
            } else {
                Ordering::Greater
            };
        }
        b.last_opened.cmp(&a.last_opened)
    });
}

fn same_folder(a: &str, b: &str) -> bool {
    let ca = clean_path_string(a);
    let cb = clean_path_string(b);
    if cfg!(windows) {
        ca.eq_ignore_ascii_case(&cb)
    } else {
        ca == cb
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_store_recent_folders_lifecycle() {
        let tmp = TempDir::new().unwrap();
        let state_file = tmp.path().join(CONFIG_FILE_NAME);
        let state_file_str = state_file.to_string_lossy().into_owned();
        let st = Store::new(&state_file_str);

        let tmp_a = TempDir::new().unwrap();
        let tmp_b = TempDir::new().unwrap();
        let dir_a = tmp_a
            .path()
            .join("project-a")
            .to_string_lossy()
            .into_owned();
        let dir_b = tmp_b
            .path()
            .join("project-b")
            .to_string_lossy()
            .into_owned();

        st.record_folder(&dir_a);
        std::thread::sleep(std::time::Duration::from_millis(2));
        st.record_folder(&dir_b);

        let snap = st.snapshot();
        assert_eq!(snap.last_folder, dir_b);
        assert_eq!(snap.recent_folders.len(), 2);
        assert_eq!(snap.recent_folders[0].path, dir_b);

        // Pinning dirA puts it ahead of unpinned dirB.
        let snap = st.toggle_pin(&dir_a);
        assert!(snap.recent_folders[0].pinned);
        assert_eq!(snap.recent_folders[0].path, dir_a);

        // Reload from disk preserves state.
        let reloaded = Store::new(&state_file_str).snapshot();
        assert_eq!(reloaded.recent_folders.len(), 2);
        assert!(reloaded.recent_folders[0].pinned);

        // Removing last folder falls back to remaining entry.
        let snap = st.remove_folder(&dir_b);
        assert_eq!(snap.recent_folders.len(), 1);
        assert_eq!(snap.last_folder, dir_a);

        // Favorite tools toggle and persist in most-recently-favorited order.
        let _ = st.toggle_favorite_tool("node");
        let snap = st.toggle_favorite_tool("go");
        assert_eq!(snap.favorite_tools, vec!["go", "node"]);

        let reloaded_fav = Store::new(&state_file_str).snapshot();
        assert_eq!(reloaded_fav.favorite_tools, vec!["go", "node"]);

        let snap = st.toggle_favorite_tool("go");
        assert_eq!(snap.favorite_tools, vec!["node"]);

        // Window state persists across reloads.
        st.save_window_state(WindowState {
            width: 1440.0,
            height: 900.0,
            maximized: true,
        });
        let reloaded_win = Store::new(&state_file_str).window_state().unwrap();
        assert_eq!(reloaded_win.width, 1440.0);
        assert_eq!(reloaded_win.height, 900.0);
        assert!(reloaded_win.maximized);
    }

    #[test]
    fn test_new_in_dir_creates_config_file_next_to_exe() {
        let exe_dir = TempDir::new().unwrap();
        let exe_dir_str = exe_dir.path().to_string_lossy().into_owned();
        let st = Store::new_in_dir(&exe_dir_str);

        let cfg_path = std::path::absolute(exe_dir.path())
            .unwrap()
            .join(CONFIG_FILE_NAME);
        assert_eq!(st.path(), cfg_path.to_string_lossy());
        assert!(cfg_path.exists());

        st.toggle_favorite_tool("maven");
        let entries: Vec<_> = fs::read_dir(exe_dir.path()).unwrap().flatten().collect();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].file_name().to_string_lossy(), CONFIG_FILE_NAME);

        let reloaded = Store::new_in_dir(&exe_dir_str).snapshot();
        assert_eq!(reloaded.favorite_tools, vec!["maven"]);
    }

    #[test]
    fn test_strip_windows_verbatim_prefix() {
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\D:\Utils\envmgr-config.json"),
            r"D:\Utils\envmgr-config.json"
        );
        assert_eq!(
            strip_windows_verbatim_prefix(r"\\?\UNC\server\share\envmgr-config.json"),
            r"\\server\share\envmgr-config.json"
        );
        assert_eq!(
            strip_windows_verbatim_prefix("/home/user/envmgr-config.json"),
            "/home/user/envmgr-config.json"
        );
    }
}
