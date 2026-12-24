package uv

import (
	"bufio"
	"bytes"
	"context"
	"encoding/json"
	"fmt"
	"io"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"strings"
	"sync"
)

var (
	ansiRegexp      = regexp.MustCompile(`\x1b\[[0-9;?]*[ -/]*[@-~]`)
	prereleaseRegex = regexp.MustCompile(`(?i)(a|b|rc|alpha|beta|dev)\d*`)
	toolHeaderRegex = regexp.MustCompile(`^([^\s]+)\s+v?([^\s]+)(?:\s+\[python\s+([^\]]+)\])?`)
)

// Client wraps calls to the local `uv` CLI binary.
type Client struct {
	binary string
}

// NewClient locates `uv` on the host and constructs a Client.
func NewClient() *Client {
	return &Client{binary: findUVBinary()}
}

// NewClientWithBinary constructs a Client pinned to a specific uv binary path.
func NewClientWithBinary(binary string) *Client {
	return &Client{binary: binary}
}

func findUVBinary() string {
	if p, err := exec.LookPath("uv"); err == nil {
		return p
	}
	home, _ := os.UserHomeDir()
	candidates := []string{
		filepath.Join(home, ".local", "bin", "uv.exe"),
		filepath.Join(home, ".local", "bin", "uv"),
		filepath.Join(home, ".cargo", "bin", "uv.exe"),
		filepath.Join(home, "scoop", "shims", "uv.exe"),
		"/usr/local/bin/uv",
		"/opt/homebrew/bin/uv",
	}
	for _, c := range candidates {
		if c == "" {
			continue
		}
		if st, err := os.Stat(c); err == nil && !st.IsDir() {
			return c
		}
	}
	return "uv"
}

func (c *Client) baseEnv() []string {
	env := os.Environ()
	return append(env, "NO_COLOR=1", "CLICOLOR=0", "CLICOLOR_FORCE=0")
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

// Run executes a uv subcommand and returns stdout, stderr, and error.
func (c *Client) Run(ctx context.Context, dir string, args ...string) (string, string, error) {
	cmd := c.command(ctx, dir, args...)
	var stdout, stderr bytes.Buffer
	cmd.Stdout = &stdout
	cmd.Stderr = &stderr
	err := cmd.Run()
	return stripANSI(stdout.String()), stripANSI(stderr.String()), err
}

// RunStreaming runs a uv subcommand and emits output lines in real time.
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
			line := strings.TrimSpace(stripANSI(scanner.Text()))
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

func stripANSI(s string) string {
	return ansiRegexp.ReplaceAllString(s, "")
}

// ValidateArg prevents empty or flag-like arguments.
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

// Overview gathers uv version, dirs, global pin, installed Pythons, and installed tools.
func (c *Client) Overview(ctx context.Context) *OverviewResponse {
	resp := &OverviewResponse{
		Info: Info{
			BinaryPath: c.binary,
		},
		InstalledPythons: []PythonEntry{},
		Tools:            []ToolEntry{},
	}

	verOut, verErr, err := c.Run(ctx, "", "--version")
	if err != nil {
		resp.Info.Available = false
		resp.Info.Error = fmt.Sprintf("未检测到可用 uv 命令: %s", firstNonEmpty(strings.TrimSpace(verErr), err.Error()))
		return resp
	}
	resp.Info.Available = true
	resp.Info.Version = strings.TrimSpace(verOut)

	var wg sync.WaitGroup
	wg.Add(7)

	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "python", "dir"); err == nil {
			resp.Info.PythonDir = strings.TrimSpace(out)
		}
	}()
	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "tool", "dir"); err == nil {
			resp.Info.ToolDir = strings.TrimSpace(out)
		}
	}()
	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "cache", "dir"); err == nil {
			resp.Info.CacheDir = strings.TrimSpace(out)
		}
	}()
	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "cache", "size", "--human", "--preview-features", "cache-size"); err == nil {
			resp.Info.CacheSize = strings.TrimSpace(out)
		}
	}()
	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "python", "pin", "--global"); err == nil {
			resp.Info.GlobalPin = strings.TrimSpace(out)
		}
	}()
	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "python", "find", "--no-project", "--show-version"); err == nil {
			resp.Info.DefaultPythonVersion = strings.TrimSpace(out)
		}
		if out, _, err := c.Run(ctx, "", "python", "find", "--no-project"); err == nil {
			resp.Info.DefaultPythonPath = strings.TrimSpace(out)
		}
	}()
	var (
		installed []PythonEntry
		tools     []ToolEntry
	)
	go func() {
		defer wg.Done()
		if out, _, err := c.Run(ctx, "", "python", "list", "--only-installed", "--output-format", "json"); err == nil {
			if parsed, perr := ParsePythonListJSON(out); perr == nil {
				installed = parsed
			}
		}
		if out, _, err := c.Run(ctx, "", "tool", "list", "--show-python"); err == nil {
			tools = ParseToolList(out)
		}
	}()
	wg.Wait()

	for i := range installed {
		if matchesPin(installed[i], resp.Info.GlobalPin) {
			installed[i].IsGlobalPin = true
		}
	}
	if installed != nil {
		resp.InstalledPythons = installed
	}
	if tools != nil {
		resp.Tools = tools
	}
	return resp
}

// PythonCatalog returns all installed + downloadable Python versions from `uv python list --output-format json`.
func (c *Client) PythonCatalog(ctx context.Context, allVersions bool, folderDir string) ([]PythonEntry, error) {
	args := []string{"python", "list", "--output-format", "json"}
	if allVersions {
		args = append(args, "--all-versions")
	}

	out, stderr, err := c.Run(ctx, "", args...)
	if err != nil {
		return nil, fmt.Errorf("获取 uv Python 列表失败: %s", firstNonEmpty(strings.TrimSpace(stderr), err.Error()))
	}

	entries, err := ParsePythonListJSON(out)
	if err != nil {
		return nil, err
	}

	globalPin := ""
	if pOut, _, err := c.Run(ctx, "", "python", "pin", "--global"); err == nil {
		globalPin = strings.TrimSpace(pOut)
	}
	folderPin := ""
	if strings.TrimSpace(folderDir) != "" {
		folderPin = readLocalPythonPin(folderDir)
	}

	for i := range entries {
		if matchesPin(entries[i], globalPin) {
			entries[i].IsGlobalPin = true
		}
		if matchesPin(entries[i], folderPin) {
			entries[i].IsFolderPin = true
		}
	}
	return entries, nil
}

// Folder inspects uv's Python pin and venv status for a specific directory.
func (c *Client) Folder(ctx context.Context, dir string) (*FolderStatus, error) {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	status := &FolderStatus{Dir: cleanDir}
	st, err := os.Stat(cleanDir)
	if err != nil || !st.IsDir() {
		status.Exists = false
		return status, nil
	}
	status.Exists = true

	pinFile := filepath.Join(cleanDir, ".python-version")
	if raw, err := os.ReadFile(pinFile); err == nil {
		status.PinFile = pinFile
		status.PinnedVersion = strings.TrimSpace(string(raw))
	}
	if st, err := os.Stat(filepath.Join(cleanDir, ".venv")); err == nil && st.IsDir() {
		status.HasVenv = true
	}
	if st, err := os.Stat(filepath.Join(cleanDir, "pyproject.toml")); err == nil && !st.IsDir() {
		status.HasPyproject = true
	}

	if out, _, err := c.Run(ctx, cleanDir, "python", "find", "--show-version"); err == nil {
		status.ResolvedVersion = strings.TrimSpace(out)
	}
	if out, _, err := c.Run(ctx, cleanDir, "python", "find"); err == nil {
		status.ResolvedPath = strings.TrimSpace(out)
	}
	return status, nil
}

// ParsePythonListJSON parses the JSON array from `uv python list --output-format json`.
func ParsePythonListJSON(raw string) ([]PythonEntry, error) {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" || trimmed == "[]" {
		return []PythonEntry{}, nil
	}
	var rawItems []struct {
		Key            string             `json:"key"`
		Version        string             `json:"version"`
		VersionParts   PythonVersionParts `json:"version_parts"`
		Path           *string            `json:"path"`
		Symlink        *string            `json:"symlink"`
		URL            *string            `json:"url"`
		OS             string             `json:"os"`
		Variant        string             `json:"variant"`
		Implementation string             `json:"implementation"`
		Arch           string             `json:"arch"`
		Libc           string             `json:"libc"`
	}
	if err := json.Unmarshal([]byte(trimmed), &rawItems); err != nil {
		return nil, fmt.Errorf("解析 uv python list JSON 失败: %w", err)
	}

	out := make([]PythonEntry, 0, len(rawItems))
	indexByKey := make(map[string]int, len(rawItems))
	for _, r := range rawItems {
		pathVal := deref(r.Path)
		entry := PythonEntry{
			Key:            r.Key,
			Version:        r.Version,
			VersionParts:   r.VersionParts,
			Path:           pathVal,
			Symlink:        deref(r.Symlink),
			URL:            deref(r.URL),
			OS:             r.OS,
			Variant:        r.Variant,
			Implementation: r.Implementation,
			Arch:           r.Arch,
			Libc:           r.Libc,
			Installed:      pathVal != "",
			IsPrerelease:   prereleaseRegex.MatchString(r.Version),
		}
		dedupeKey := pythonEntryDedupeKey(entry)
		if idx, exists := indexByKey[dedupeKey]; exists {
			out[idx] = mergePythonEntry(out[idx], entry)
			continue
		}
		indexByKey[dedupeKey] = len(out)
		out = append(out, entry)
	}
	return out, nil
}

func pythonEntryDedupeKey(e PythonEntry) string {
	if k := strings.TrimSpace(e.Key); k != "" {
		return strings.ToLower(k)
	}
	return strings.ToLower(fmt.Sprintf("%s|%s|%s|%s|%s", e.Implementation, e.Version, e.Variant, e.OS, e.Arch))
}

func mergePythonEntry(existing, candidate PythonEntry) PythonEntry {
	winner, other := existing, candidate
	if pythonEntryRank(candidate) > pythonEntryRank(existing) {
		winner, other = candidate, existing
	}
	if winner.URL == "" && other.URL != "" {
		winner.URL = other.URL
	}
	if winner.Path == "" && other.Path != "" {
		winner.Path = other.Path
		winner.Installed = true
	}
	return winner
}

func pythonEntryRank(e PythonEntry) int {
	if !e.Installed {
		return 0
	}
	score := 10
	if e.Symlink == "" {
		score += 4
	}
	if !isShimPath(e.Path) {
		score += 8
	}
	return score
}

func isShimPath(p string) bool {
	norm := strings.ToLower(filepath.ToSlash(p))
	return strings.Contains(norm, "/shims/")
}

// ParseToolList parses the output of `uv tool list --show-python`.
func ParseToolList(raw string) []ToolEntry {
	trimmed := strings.TrimSpace(raw)
	if trimmed == "" || strings.EqualFold(trimmed, "No tools installed") {
		return []ToolEntry{}
	}

	var tools []ToolEntry
	for _, line := range strings.Split(trimmed, "\n") {
		line = strings.TrimRight(line, "\r")
		if strings.TrimSpace(line) == "" {
			continue
		}
		if strings.HasPrefix(line, "- ") {
			if len(tools) > 0 {
				exe := strings.TrimSpace(strings.TrimPrefix(line, "- "))
				if exe != "" {
					tools[len(tools)-1].Executables = append(tools[len(tools)-1].Executables, exe)
				}
			}
			continue
		}
		if m := toolHeaderRegex.FindStringSubmatch(strings.TrimSpace(line)); m != nil {
			tools = append(tools, ToolEntry{
				Name:        m[1],
				Version:     m[2],
				Python:      strings.TrimSpace(m[3]),
				Executables: []string{},
			})
		}
	}
	return tools
}

func readLocalPythonPin(dir string) string {
	raw, err := os.ReadFile(filepath.Join(filepath.Clean(dir), ".python-version"))
	if err != nil {
		return ""
	}
	lines := strings.Split(strings.TrimSpace(string(raw)), "\n")
	if len(lines) == 0 {
		return ""
	}
	return strings.TrimSpace(lines[0])
}

func matchesPin(entry PythonEntry, pin string) bool {
	p := strings.TrimSpace(pin)
	if p == "" {
		return false
	}
	lowPin := strings.ToLower(p)
	if strings.EqualFold(entry.Version, p) || strings.EqualFold(entry.Key, p) {
		return true
	}
	// Match e.g. "3.12" against default cpython 3.12.x
	if strings.EqualFold(entry.Implementation, "cpython") && (entry.Variant == "" || entry.Variant == "default") {
		if strings.HasPrefix(strings.ToLower(entry.Version), lowPin+".") {
			return true
		}
	}
	return false
}

func deref(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}

func firstNonEmpty(vals ...string) string {
	for _, v := range vals {
		if v != "" {
			return v
		}
	}
	return ""
}
