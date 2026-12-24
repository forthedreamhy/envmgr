package mise

// DoctorInfo summarizes the local mise installation and paths.
type DoctorInfo struct {
	Version          string            `json:"version"`
	BinaryPath       string            `json:"binary_path"`
	Activated        bool              `json:"activated"`
	ConfigFiles      []string          `json:"config_files"`
	Dirs             map[string]string `json:"dirs"`
	GlobalConfigPath string            `json:"global_config_path"`
}

// ToolSource identifies which config file requested a tool version.
type ToolSource struct {
	Type string `json:"type"`
	Path string `json:"path"`
}

// ToolVersion represents a single tool version entry returned by `mise ls --json`.
type ToolVersion struct {
	Tool             string        `json:"tool"`
	Version          string        `json:"version"`
	RequestedVersion string        `json:"requested_version"`
	InstallPath      string        `json:"install_path"`
	Source           *ToolSource   `json:"source,omitempty"`
	Installed        bool          `json:"installed"`
	Active           bool          `json:"active"`
	IsGlobal         bool          `json:"is_global"`
	IsPrunable       bool          `json:"is_prunable"`
	Outdated         *OutdatedInfo `json:"outdated,omitempty"`
}

// OutdatedInfo optionally holds latest version metadata when queried.
type OutdatedInfo struct {
	Current string `json:"current"`
	Latest  string `json:"latest"`
}

// ConfigFile represents an entry returned by `mise config --json`.
type ConfigFile struct {
	Path     string   `json:"path"`
	Tools    []string `json:"tools"`
	Override bool     `json:"override"`
	IsGlobal bool     `json:"is_global"`
	InFolder bool     `json:"in_folder"`
}

// RegistryTool represents an entry from `mise registry --json`.
type RegistryTool struct {
	Short       string   `json:"short"`
	Backends    []string `json:"backends"`
	Bins        []string `json:"bins,omitempty"`
	Description string   `json:"description,omitempty"`
	Aliases     []string `json:"aliases,omitempty"`
}

// RemoteVersion represents an available installable version from `mise ls-remote --json`.
type RemoteVersion struct {
	Version        string `json:"version"`
	CreatedAt      string `json:"created_at,omitempty"`
	Installed      bool   `json:"installed"`
	IsGlobal       bool   `json:"is_global"`
	IsFolderActive bool   `json:"is_folder_active"`
}

// OverviewResponse bundles environment info, global defaults, and installed versions.
type OverviewResponse struct {
	MiseAvailable  bool          `json:"mise_available"`
	MiseError      string        `json:"mise_error,omitempty"`
	Doctor         *DoctorInfo   `json:"doctor,omitempty"`
	GlobalTools    []ToolVersion `json:"global_tools"`
	InstalledTools []ToolVersion `json:"installed_tools"`
	PrunableTools  []ToolVersion `json:"prunable_tools"`
}

// FolderStatus describes mise configuration and effective tool versions for a directory.
type FolderStatus struct {
	Dir                string        `json:"dir"`
	Exists             bool          `json:"exists"`
	Untrusted          bool          `json:"untrusted"`
	UntrustedMessage   string        `json:"untrusted_message,omitempty"`
	Configs            []ConfigFile  `json:"configs"`
	Tools              []ToolVersion `json:"tools"`
	LocalConfigPath    string        `json:"local_config_path,omitempty"`
	LocalConfigContent string        `json:"local_config_content,omitempty"`
}
