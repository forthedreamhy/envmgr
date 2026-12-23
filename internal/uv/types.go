package uv

// Info summarizes the local uv installation, directories, and global Python pin.
type Info struct {
	Available            bool   `json:"available"`
	Error                string `json:"error,omitempty"`
	Version              string `json:"version"`
	BinaryPath           string `json:"binary_path"`
	PythonDir            string `json:"python_dir"`
	ToolDir              string `json:"tool_dir"`
	CacheDir             string `json:"cache_dir"`
	CacheSize            string `json:"cache_size"`
	GlobalPin            string `json:"global_pin"`
	DefaultPythonVersion string `json:"default_python_version"`
	DefaultPythonPath    string `json:"default_python_path"`
}

// PythonVersionParts breaks down major.minor.patch.
type PythonVersionParts struct {
	Major int `json:"major"`
	Minor int `json:"minor"`
	Patch int `json:"patch"`
}

// PythonEntry represents an installed or downloadable Python interpreter known to uv.
type PythonEntry struct {
	Key            string             `json:"key"`
	Version        string             `json:"version"`
	VersionParts   PythonVersionParts `json:"version_parts"`
	Path           string             `json:"path,omitempty"`
	Symlink        string             `json:"symlink,omitempty"`
	URL            string             `json:"url,omitempty"`
	OS             string             `json:"os"`
	Variant        string             `json:"variant"`
	Implementation string             `json:"implementation"`
	Arch           string             `json:"arch"`
	Libc           string             `json:"libc"`
	Installed      bool               `json:"installed"`
	IsGlobalPin    bool               `json:"is_global_pin"`
	IsFolderPin    bool               `json:"is_folder_pin"`
	IsPrerelease   bool               `json:"is_prerelease"`
}

// ToolEntry represents a globally installed uv tool (`uv tool list`).
type ToolEntry struct {
	Name        string   `json:"name"`
	Version     string   `json:"version"`
	Python      string   `json:"python,omitempty"`
	Executables []string `json:"executables"`
}

// OverviewResponse bundles uv environment info, installed Pythons, and installed tools.
type OverviewResponse struct {
	Info             Info          `json:"info"`
	InstalledPythons []PythonEntry `json:"installed_pythons"`
	Tools            []ToolEntry   `json:"tools"`
}

// FolderStatus describes uv Python pin and virtual environment state for a folder.
type FolderStatus struct {
	Dir             string `json:"dir"`
	Exists          bool   `json:"exists"`
	PinnedVersion   string `json:"pinned_version"`
	PinFile         string `json:"pin_file,omitempty"`
	ResolvedVersion string `json:"resolved_version,omitempty"`
	ResolvedPath    string `json:"resolved_path,omitempty"`
	HasVenv         bool   `json:"has_venv"`
	HasPyproject    bool   `json:"has_pyproject"`
}
