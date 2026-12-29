use serde::{Deserialize, Deserializer, Serialize};

pub(crate) fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Summarizes the local uv installation, directories, and global Python pin.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Info {
    pub available: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub binary_path: String,
    #[serde(default)]
    pub python_dir: String,
    #[serde(default)]
    pub tool_dir: String,
    #[serde(default)]
    pub cache_dir: String,
    #[serde(default)]
    pub cache_size: String,
    #[serde(default)]
    pub global_pin: String,
    #[serde(default)]
    pub default_python_version: String,
    #[serde(default)]
    pub default_python_path: String,
}

/// Breaks down major.minor.patch.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct PythonVersionParts {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub major: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub minor: i32,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub patch: i32,
}

/// Represents an installed or downloadable Python interpreter known to uv.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct PythonEntry {
    #[serde(default)]
    pub key: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub version_parts: PythonVersionParts,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub symlink: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub url: String,
    #[serde(default)]
    pub os: String,
    #[serde(default)]
    pub variant: String,
    #[serde(default)]
    pub implementation: String,
    #[serde(default)]
    pub arch: String,
    #[serde(default)]
    pub libc: String,
    #[serde(default)]
    pub installed: bool,
    #[serde(default)]
    pub is_global_pin: bool,
    #[serde(default)]
    pub is_folder_pin: bool,
    #[serde(default)]
    pub is_prerelease: bool,
}

/// Represents a globally installed uv tool (`uv tool list`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct ToolEntry {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub python: String,
    #[serde(default)]
    pub executables: Vec<String>,
}

/// Bundles uv environment info, installed Pythons, and installed tools.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OverviewResponse {
    pub info: Info,
    #[serde(default)]
    pub installed_pythons: Vec<PythonEntry>,
    #[serde(default)]
    pub tools: Vec<ToolEntry>,
}

/// Describes uv Python pin and virtual environment state for a folder.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderStatus {
    pub dir: String,
    pub exists: bool,
    #[serde(default)]
    pub pinned_version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub pin_file: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resolved_version: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub resolved_path: String,
    #[serde(default)]
    pub has_venv: bool,
    #[serde(default)]
    pub has_pyproject: bool,
}
