use std::collections::BTreeMap;

use serde::{Deserialize, Deserializer, Serialize};

pub(crate) fn deserialize_null_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    T: Default + Deserialize<'de>,
    D: Deserializer<'de>,
{
    Ok(Option::<T>::deserialize(deserializer)?.unwrap_or_default())
}

/// Summarizes the local mise installation and paths.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DoctorInfo {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub version: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub binary_path: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub activated: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub config_files: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub dirs: BTreeMap<String, String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub global_config_path: String,
}

/// Identifies which config file requested a tool version.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolSource {
    #[serde(
        rename = "type",
        default,
        deserialize_with = "deserialize_null_default"
    )]
    pub r#type: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub path: String,
}

/// Optionally holds latest version metadata when queried.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OutdatedInfo {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub current: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub latest: String,
}

/// Represents a single tool version entry returned by `mise ls --json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ToolVersion {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub tool: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub version: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub requested_version: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub install_path: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<ToolSource>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub installed: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub active: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_global: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_prunable: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outdated: Option<OutdatedInfo>,
}

/// Represents an entry returned by `mise config --json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ConfigFile {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub path: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub tools: Vec<String>,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub r#override: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_global: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub in_folder: bool,
}

/// Represents an entry from `mise registry --json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RegistryTool {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub short: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub backends: Vec<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_null_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub bins: Vec<String>,
    #[serde(
        default,
        deserialize_with = "deserialize_null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub description: String,
    #[serde(
        default,
        deserialize_with = "deserialize_null_default",
        skip_serializing_if = "Vec::is_empty"
    )]
    pub aliases: Vec<String>,
}

/// Represents an available installable version from `mise ls-remote --json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RemoteVersion {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub version: String,
    #[serde(
        default,
        deserialize_with = "deserialize_null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub created_at: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub installed: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_global: bool,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub is_folder_active: bool,
}

/// Bundles environment info, global defaults, and installed versions.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct OverviewResponse {
    pub mise_available: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mise_error: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub doctor: Option<DoctorInfo>,
    #[serde(default)]
    pub global_tools: Vec<ToolVersion>,
    #[serde(default)]
    pub installed_tools: Vec<ToolVersion>,
    #[serde(default)]
    pub prunable_tools: Vec<ToolVersion>,
}

/// Describes mise configuration and effective tool versions for a directory.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct FolderStatus {
    pub dir: String,
    pub exists: bool,
    pub untrusted: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub untrusted_message: String,
    #[serde(default)]
    pub configs: Vec<ConfigFile>,
    #[serde(default)]
    pub tools: Vec<ToolVersion>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_config_path: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub local_config_content: String,
}

/// Represents a tool with an available newer release from `mise outdated --json`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct OutdatedTool {
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub tool: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub requested: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub current: String,
    #[serde(default, deserialize_with = "deserialize_null_default")]
    pub latest: String,
    #[serde(
        default,
        deserialize_with = "deserialize_null_default",
        skip_serializing_if = "String::is_empty"
    )]
    pub bump: String,
}
