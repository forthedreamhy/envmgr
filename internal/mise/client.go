package mise

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"runtime"
	"slices"
	"strings"
	"sync"
	"time"
)

var ansiRegexp = regexp.MustCompile(`\x1b\[[0-9;?]*[ -/]*[@-~]`)

// Client wraps calls to the local `mise` CLI binary.
type Client struct {
	binary string

	mu            sync.RWMutex
	registryCache []RegistryTool
	registryAt    time.Time
	doctorCache   *DoctorInfo
	doctorAt      time.Time
}

// NewClient locates `mise` on the host and constructs a Client.
func NewClient() *Client {
	return &Client{
		binary: findMiseBinary(),
	}
}

// NewClientWithBinary constructs a Client pinned to a specific mise binary path.
func NewClientWithBinary(binary string) *Client {
	return &Client{
		binary: binary,
	}
}

func findMiseBinary() string {
	if p, err := exec.LookPath("mise"); err == nil {
		return p
	}
	home, _ := os.UserHomeDir()
	localAppData := os.Getenv("LOCALAPPDATA")
	candidates := []string{
		filepath.Join(home, ".local", "bin", "mise.exe"),
		filepath.Join(home, ".local", "bin", "mise"),
		filepath.Join(localAppData, "mise", "mise.exe"),
		filepath.Join(home, "scoop", "shims", "mise.exe"),
		filepath.Join(home, ".cargo", "bin", "mise.exe"),
		"/usr/local/bin/mise",
		"/opt/homebrew/bin/mise",
	}
	for _, c := range candidates {
		if c == "" {
			continue
		}
		if st, err := os.Stat(c); err == nil && !st.IsDir() {
			return c
		}
	}
	return "mise"
}

// Binary returns the resolved path or command name of mise.
func (c *Client) Binary() string {
	return c.binary
}

func (c *Client) baseEnv() []string {
	env := os.Environ()
	overrides := []string{
		"NO_COLOR=1",
		"CLICOLOR=0",
		"CLICOLOR_FORCE=0",
		"MISE_YES=1",
	}
	return append(env, overrides...)
}

func (c *Client) command(ctx context.Context, dir string, args ...string) *exec.Cmd {
	cmd := exec.CommandContext(ctx, c.binary, args...)
	if dir != "" {
		cmd.Dir = dir
	}
	cmd.Env = c.baseEnv()
	configureCmd(cmd)
	return cmd
}

// Run executes a mise subcommand and returns stdout, stderr, and error.
func (c *Client) Run(ctx context.Context, dir string, args ...string) (string, string, error) {
	cmd := c.command(ctx, dir, args...)
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	return StripANSI(stdout.String()), StripANSI(stderr.String()), err
}

// RunStreaming executes a mise subcommand and streams combined stdout/stderr lines.
func (c *Client) RunStreaming(ctx context.Context, dir string, onLine func(string), args ...string) error {
	cmd := c.command(ctx, dir, args...)
	pr, pw := io.Pipe()
	cmd.Stdout = pw
	cmd.Stderr = pw

	if err := cmd.Start(); err != nil {
		_ = pr.Close()
		_ = pw.Close()
		return err
	}

	readDone := make(chan struct{})
	go func() {
		defer close(readDone)
		scanner := bufio.NewScanner(pr)
		scanner.Buffer(make([]byte, 0, 64*1024), 1024*1024)
		scanner.Split(scanLinesOrCR)
		for scanner.Scan() {
			line := strings.TrimSpace(StripANSI(scanner.Text()))
			if line != "" && onLine != nil {
				onLine(line)
			}
		}
	}()

	waitErr := cmd.Wait()
	_ = pw.Close()
	<-readDone
	_ = pr.Close()
	return waitErr
}

// scanLinesOrCR splits on \n or \r so progress indicators emit cleanly.
func scanLinesOrCR(data []byte, atEOF bool) (advance int, token []byte, err error) {
	if atEOF && len(data) == 0 {
		return 0, nil, nil
	}
	for i, b := range data {
		if b == '\n' || b == '\r' {
			adv := i + 1
			if b == '\r' && i+1 < len(data) && data[i+1] == '\n' {
				adv++
			}
			return adv, data[:i], nil
		}
	}
	if atEOF {
		return len(data), data, nil
	}
	return 0, nil, nil
}

// StripANSI removes terminal escape sequences.
func StripANSI(s string) string {
	return ansiRegexp.ReplaceAllString(s, "")
}

// ValidateArg prevents empty values or CLI flag injection.
func ValidateArg(name, val string) error {
	v := strings.TrimSpace(val)
	if v == "" {
		return fmt.Errorf("%s 不能为空", name)
	}
	if strings.HasPrefix(v, "-") {
		return fmt.Errorf("%s 不能以 '-' 开头", name)
	}
	if strings.ContainsAny(v, "\r\n\x00") {
		return fmt.Errorf("%s 包含非法字符", name)
	}
	return nil
}

// Doctor returns mise version, directories, and global config info.
func (c *Client) Doctor(ctx context.Context, forceRefresh bool) (*DoctorInfo, error) {
	if !forceRefresh {
		c.mu.RLock()
		if c.doctorCache != nil && time.Since(c.doctorAt) < 30*time.Second {
			cp := *c.doctorCache
			c.mu.RUnlock()
			return &cp, nil
		}
		c.mu.RUnlock()
	}

	verOut, verErr, err := c.Run(ctx, "", "--version")
	if err != nil {
		return nil, fmt.Errorf("无法执行 mise: %w (%s)", err, strings.TrimSpace(verErr))
	}

	docOut, _, docErr := c.Run(ctx, "", "doctor", "--json")
	info := &DoctorInfo{
		Version:    strings.TrimSpace(verOut),
		BinaryPath: c.binary,
		Dirs:       map[string]string{},
	}
	if docErr == nil && strings.TrimSpace(docOut) != "" {
		var raw struct {
			Activated   bool              `json:"activated"`
			ConfigFiles []string          `json:"config_files"`
			Dirs        map[string]string `json:"dirs"`
		}
		if err := json.Unmarshal([]byte(docOut), &raw); err == nil {
			info.Activated = raw.Activated
			info.ConfigFiles = raw.ConfigFiles
			if raw.Dirs != nil {
				info.Dirs = raw.Dirs
			}
		}
	}
	if cfgDir := info.Dirs["config"]; cfgDir != "" {
		info.GlobalConfigPath = filepath.Join(cfgDir, "config.toml")
	}

	c.mu.Lock()
	cp := *info
	c.doctorCache = &cp
	c.doctorAt = time.Now()
	c.mu.Unlock()

	return info, nil
}

// ParseLSJSON parses the JSON map returned by `mise ls --json`.
func ParseLSJSON(raw string, globalConfigDir string) ([]ToolVersion, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" || trimmed == "{}" {
		return []ToolVersion{}, nil
	}
	var m map[string][]ToolVersion
	if err := json.Unmarshal([]byte(trimmed), &m); err != nil {
		return nil, err
	}

	var out []ToolVersion
	for tool, versions := range m {
		for _, v := range versions {
			v.Tool = tool
			if v.Source != nil && isUnderDir(v.Source.Path, globalConfigDir) {
				v.IsGlobal = true
			}
			out = append(out, v)
		}
	}
	sortToolVersions(out)
	return out, nil
}

func sortToolVersions(items []ToolVersion) {
	slices.SortFunc(items, func(a, b ToolVersion) int {
		if cmp := strings.Compare(strings.ToLower(a.Tool), strings.ToLower(b.Tool)); cmp != 0 {
			return cmp
		}
		return CompareVersionDesc(a.Version, b.Version)
	})
}

// Overview gathers doctor info, global default tools, installed tools, and prunable tools.
func (c *Client) Overview(ctx context.Context) *OverviewResponse {
	resp := &OverviewResponse{
		GlobalTools:    []ToolVersion{},
		InstalledTools: []ToolVersion{},
		PrunableTools:  []ToolVersion{},
	}

	doc, err := c.Doctor(ctx, false)
	if err != nil {
		resp.MiseAvailable = false
		resp.MiseError = err.Error()
		return resp
	}
	resp.MiseAvailable = true
	resp.Doctor = doc

	globalCfgDir := doc.Dirs["config"]

	var (
		wg          sync.WaitGroup
		globalTools []ToolVersion
		instTools   []ToolVersion
		prunable    []ToolVersion
	)

	wg.Add(3)
	go func() {
		defer wg.Done()
		out, _, err := c.Run(ctx, "", "ls", "--global", "--json")
		if err == nil {
			if parsed, perr := ParseLSJSON(out, globalCfgDir); perr == nil {
				for i := range parsed {
					parsed[i].IsGlobal = true
				}
				globalTools = parsed
			}
		}
	}()
	go func() {
		defer wg.Done()
		out, _, err := c.Run(ctx, "", "ls", "--installed", "--json")
		if err == nil {
			if parsed, perr := ParseLSJSON(out, globalCfgDir); perr == nil {
				instTools = parsed
			}
		}
	}()
	go func() {
		defer wg.Done()
		out, _, err := c.Run(ctx, "", "ls", "--prunable", "--json")
		if err == nil {
			if parsed, perr := ParseLSJSON(out, globalCfgDir); perr == nil {
				prunable = parsed
			}
		}
	}()
	wg.Wait()

	// Cross-reference global & prunable flags onto installed versions.
	globalSet := make(map[string]bool, len(globalTools))
	for _, g := range globalTools {
		globalSet[toolVerKey(g.Tool, g.Version)] = true
	}
	prunableSet := make(map[string]bool, len(prunable))
	for _, p := range prunable {
		prunableSet[toolVerKey(p.Tool, p.Version)] = true
	}
	for i := range instTools {
		k := toolVerKey(instTools[i].Tool, instTools[i].Version)
		if globalSet[k] {
			instTools[i].IsGlobal = true
		}
		if prunableSet[k] {
			instTools[i].IsPrunable = true
		}
	}

	if globalTools != nil {
		resp.GlobalTools = globalTools
	}
	if instTools != nil {
		resp.InstalledTools = instTools
	}
	if prunable != nil {
		resp.PrunableTools = prunable
	}
	return resp
}

// Registry returns the searchable catalog of tools from `mise registry --json`.
func (c *Client) Registry(ctx context.Context, forceRefresh bool) ([]RegistryTool, error) {
	if !forceRefresh {
		c.mu.RLock()
		if len(c.registryCache) > 0 && time.Since(c.registryAt) < 10*time.Minute {
			res := slices.Clone(c.registryCache)
			c.mu.RUnlock()
			return res, nil
		}
		c.mu.RUnlock()
	}

	out, stderr, err := c.Run(ctx, "", "registry", "--json")
	if err != nil {
		return nil, fmt.Errorf("获取工具列表失败: %w (%s)", err, strings.TrimSpace(stderr))
	}
	var tools []RegistryTool
	if err := json.Unmarshal([]byte(out), &tools); err != nil {
		return nil, fmt.Errorf("解析 registry JSON 失败: %w", err)
	}

	c.mu.Lock()
	c.registryCache = tools
	c.registryAt = time.Now()
	c.mu.Unlock()

	return slices.Clone(tools), nil
}

// RemoteVersions returns installable versions for a tool, newest first, annotated with local state.
func (c *Client) RemoteVersions(ctx context.Context, tool string, includePrerelease bool, folderDir string) ([]RemoteVersion, error) {
	if err := ValidateArg("工具名", tool); err != nil {
		return nil, err
	}
	tool = strings.TrimSpace(tool)

	args := []string{"ls-remote", "--json"}
	if includePrerelease {
		args = append(args, "--prerelease")
	}
	args = append(args, tool)

	out, stderr, err := c.Run(ctx, "", args...)
	if err != nil {
		msg := strings.TrimSpace(stderr)
		if msg == "" {
			msg = strings.TrimSpace(out)
		}
		return nil, fmt.Errorf("获取 %s 远程版本失败: %s", tool, msg)
	}

	versions, err := ParseRemoteVersions(out)
	if err != nil {
		return nil, err
	}

	// Annotate installed, global, and folder-active markers.
	doc, _ := c.Doctor(ctx, false)
	globalCfgDir := ""
	if doc != nil {
		globalCfgDir = doc.Dirs["config"]
	}

	installedSet := map[string]bool{}
	globalSet := map[string]bool{}
	folderSet := map[string]bool{}

	if instOut, _, err := c.Run(ctx, "", "ls", "--installed", "--json", tool); err == nil {
		if parsed, perr := ParseLSJSON(instOut, globalCfgDir); perr == nil {
			for _, item := range parsed {
				installedSet[item.Version] = true
			}
		}
	}
	if globOut, _, err := c.Run(ctx, "", "ls", "--global", "--json", tool); err == nil {
		if parsed, perr := ParseLSJSON(globOut, globalCfgDir); perr == nil {
			for _, item := range parsed {
				globalSet[item.Version] = true
			}
		}
	}
	if strings.TrimSpace(folderDir) != "" {
		if fOut, _, err := c.Run(ctx, "", "ls", "-C", folderDir, "--json", tool); err == nil {
			if parsed, perr := ParseLSJSON(fOut, globalCfgDir); perr == nil {
				for _, item := range parsed {
					if item.Source != nil || item.Active {
						folderSet[item.Version] = true
					}
				}
			}
		}
	}

	for i := range versions {
		v := versions[i].Version
		versions[i].Installed = installedSet[v]
		versions[i].IsGlobal = globalSet[v]
		versions[i].IsFolderActive = folderSet[v]
	}

	return versions, nil
}

// ParseRemoteVersions parses `mise ls-remote --json` output (or plain line fallback) and reverses to newest-first.
func ParseRemoteVersions(raw string) ([]RemoteVersion, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" {
		return []RemoteVersion{}, nil
	}

	var versions []RemoteVersion
	if strings.HasPrefix(trimmed, "[") {
		if err := json.Unmarshal([]byte(trimmed), &versions); err == nil {
			slices.Reverse(versions)
			return versions, nil
		}
	}

	// Fallback: plain newline-separated versions
	for _, line := range strings.Split(trimmed, "\n") {
		v := strings.TrimSpace(line)
		if v != "" {
			versions = append(versions, RemoteVersion{Version: v})
		}
	}
	slices.Reverse(versions)
	return versions, nil
}

// Folder inspects mise configs and active versions for a chosen directory.
func (c *Client) Folder(ctx context.Context, dir string) (*FolderStatus, error) {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	if cleanDir == "" || cleanDir == "." {
		return nil, errors.New("文件夹路径不能为空")
	}

	status := &FolderStatus{
		Dir:     cleanDir,
		Configs: []ConfigFile{},
		Tools:   []ToolVersion{},
	}

	st, err := os.Stat(cleanDir)
	if err != nil || !st.IsDir() {
		status.Exists = false
		return status, nil
	}
	status.Exists = true

	doc, _ := c.Doctor(ctx, false)
	globalCfgDir := ""
	if doc != nil {
		globalCfgDir = doc.Dirs["config"]
	}

	lsOut, lsErr, err := c.Run(ctx, "", "ls", "-C", cleanDir, "--json")
	if err != nil {
		if IsUntrustedError(lsErr) || IsUntrustedError(lsOut) {
			status.Untrusted = true
			status.UntrustedMessage = firstNonEmpty(strings.TrimSpace(lsErr), strings.TrimSpace(lsOut))
			c.populateLocalConfigPreview(status)
			return status, nil
		}
		return nil, fmt.Errorf("读取目录版本失败: %s", firstNonEmpty(strings.TrimSpace(lsErr), err.Error()))
	}

	tools, err := ParseLSJSON(lsOut, globalCfgDir)
	if err != nil {
		return nil, fmt.Errorf("解析目录版本失败: %w", err)
	}
	// Keep only tools that have a source (requested by local or global config) or are active in this folder.
	effective := make([]ToolVersion, 0, len(tools))
	for _, t := range tools {
		if t.Source != nil || t.Active {
			effective = append(effective, t)
		}
	}
	status.Tools = effective

	cfgOut, _, cfgErr := c.Run(ctx, "", "config", "-C", cleanDir, "--json")
	if cfgErr == nil && strings.TrimSpace(cfgOut) != "" {
		var cfgs []ConfigFile
		if json.Unmarshal([]byte(cfgOut), &cfgs) == nil {
			for i := range cfgs {
				cfgs[i].IsGlobal = isUnderDir(cfgs[i].Path, globalCfgDir)
				cfgs[i].InFolder = samePath(filepath.Dir(cfgs[i].Path), cleanDir)
			}
			status.Configs = cfgs
		}
	}

	c.populateLocalConfigPreview(status)
	return status, nil
}

func (c *Client) populateLocalConfigPreview(status *FolderStatus) {
	// Prefer a config reported by mise that resides directly inside the selected folder.
	for _, cfg := range status.Configs {
		if cfg.InFolder && !cfg.IsGlobal {
			status.LocalConfigPath = cfg.Path
			break
		}
	}
	if status.LocalConfigPath == "" {
		candidates := []string{"mise.toml", ".mise.toml", "mise.local.toml", ".mise.local.toml", ".tool-versions"}
		for _, name := range candidates {
			p := filepath.Join(status.Dir, name)
			if st, err := os.Stat(p); err == nil && !st.IsDir() {
				status.LocalConfigPath = p
				break
			}
		}
	}
	if status.LocalConfigPath != "" {
		if data, err := os.ReadFile(status.LocalConfigPath); err == nil {
			if len(data) > 16*1024 {
				data = data[:16*1024]
			}
			status.LocalConfigContent = string(data)
		}
	}
}

// ResolveFolderTargetPath determines the config file path to write when switching versions in a folder.
func ResolveFolderTargetPath(dir string, targetFile string) string {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	switch strings.TrimSpace(targetFile) {
	case "", "auto":
		for _, name := range []string{"mise.toml", ".mise.toml", ".tool-versions"} {
			p := filepath.Join(cleanDir, name)
			if st, err := os.Stat(p); err == nil && !st.IsDir() {
				return p
			}
		}
		return filepath.Join(cleanDir, "mise.toml")
	case "mise.toml", ".mise.toml", "mise.local.toml", ".mise.local.toml", ".tool-versions":
		return filepath.Join(cleanDir, targetFile)
	default:
		if filepath.IsAbs(targetFile) {
			return filepath.Clean(targetFile)
		}
		return filepath.Join(cleanDir, filepath.Base(targetFile))
	}
}

// IsUntrustedError checks whether mise rejected a directory due to untrusted config.
func IsUntrustedError(msg string) bool {
	lower := strings.ToLower(msg)
	return strings.Contains(lower, "untrusted") || strings.Contains(lower, "mise trust")
}

func toolVerKey(tool, version string) string {
	return strings.ToLower(tool) + "@" + version
}

func normalizePath(p string) string {
	if p == "" {
		return ""
	}
	cleaned := filepath.Clean(p)
	if runtime.GOOS == "windows" {
		return strings.ToLower(cleaned)
	}
	return cleaned
}

func samePath(a, b string) bool {
	if a == "" || b == "" {
		return false
	}
	return normalizePath(a) == normalizePath(b)
}

func isUnderDir(filePath, dir string) bool {
	if filePath == "" || dir == "" {
		return false
	}
	fp := normalizePath(filePath)
	dp := normalizePath(dir)
	if fp == dp {
		return true
	}
	sep := string(filepath.Separator)
	if !strings.HasSuffix(dp, sep) {
		dp += sep
	}
	return strings.HasPrefix(fp, dp)
}

func firstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if v != "" {
			return v
		}
	}
	return ""
}

// CompareVersionDesc sorts semantic-like version strings in descending order.
func CompareVersionDesc(a, b string) int {
	pa := splitVersionTokens(a)
	pb := splitVersionTokens(b)
	n := min(len(pa), len(pb))
	for i := 0; i < n; i++ {
		if pa[i].isNum && pb[i].isNum {
			if pa[i].num != pb[i].num {
				if pa[i].num > pb[i].num {
					return -1
				}
				return 1
			}
			continue
		}
		if pa[i].raw != pb[i].raw {
			if pa[i].raw > pb[i].raw {
				return -1
			}
			return 1
		}
	}
	if len(pa) != len(pb) {
		if len(pa) > len(pb) {
			return -1
		}
		return 1
	}
	return 0
}

type verToken struct {
	isNum bool
	num   int
	raw   string
}

func splitVersionTokens(v string) []verToken {
	parts := strings.FieldsFunc(v, func(r rune) bool {
		return r == '.' || r == '-' || r == '_' || r == '+'
	})
	tokens := make([]verToken, 0, len(parts))
	for _, p := range parts {
		n := 0
		isNum := len(p) > 0
		for _, ch := range p {
			if ch < '0' || ch > '9' {
				isNum = false
				break
			}
			n = n*10 + int(ch-'0')
		}
		tokens = append(tokens, verToken{isNum: isNum, num: n, raw: p})
	}
	return tokens
}
