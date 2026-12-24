package server

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"io/fs"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/forthedreamhy/envmgr/internal/mise"
	"github.com/forthedreamhy/envmgr/internal/store"
	"github.com/forthedreamhy/envmgr/internal/tasks"
	"github.com/forthedreamhy/envmgr/internal/uv"
)

// FolderPickerFunc opens a native OS directory selection dialog.
type FolderPickerFunc func(defaultDir string) (string, error)

// Server wires HTTP API handlers and embedded static UI assets.
type Server struct {
	client     *mise.Client
	uvClient   *uv.Client
	store      *store.Store
	tasks      *tasks.Manager
	pickFolder FolderPickerFunc
	mux        *http.ServeMux
}

// New constructs the HTTP handler serving `/api/*` and optionally embedded static assets.
func New(client *mise.Client, uvClient *uv.Client, st *store.Store, tm *tasks.Manager, assets fs.FS, pickFolder FolderPickerFunc) *Server {
	if uvClient == nil {
		uvClient = uv.NewClient()
	}
	s := &Server{
		client:     client,
		uvClient:   uvClient,
		store:      st,
		tasks:      tm,
		pickFolder: pickFolder,
		mux:        http.NewServeMux(),
	}
	s.registerRoutes(assets)
	return s
}

// ServeHTTP dispatches incoming requests.
func (s *Server) ServeHTTP(w http.ResponseWriter, r *http.Request) {
	s.mux.ServeHTTP(w, r)
}

func (s *Server) registerRoutes(assets fs.FS) {
	s.mux.HandleFunc("GET /api/overview", s.handleOverview)
	s.mux.HandleFunc("GET /api/registry", s.handleRegistry)
	s.mux.HandleFunc("GET /api/remote", s.handleRemote)
	s.mux.HandleFunc("GET /api/state", s.handleState)
	s.mux.HandleFunc("GET /api/folder", s.handleFolder)
	s.mux.HandleFunc("POST /api/folders/pick", s.handlePickFolder)
	s.mux.HandleFunc("POST /api/folders/pin", s.handlePinFolder)
	s.mux.HandleFunc("POST /api/folders/remove", s.handleRemoveFolder)
	s.mux.HandleFunc("POST /api/folders/open-explorer", s.handleOpenExplorer)
	s.mux.HandleFunc("POST /api/tools/favorite", s.handleFavoriteTool)

	s.mux.HandleFunc("POST /api/actions/use", s.handleUse)
	s.mux.HandleFunc("POST /api/actions/install", s.handleInstall)
	s.mux.HandleFunc("POST /api/actions/uninstall", s.handleUninstall)
	s.mux.HandleFunc("POST /api/actions/unuse", s.handleUnuse)
	s.mux.HandleFunc("POST /api/actions/trust", s.handleTrust)
	s.mux.HandleFunc("POST /api/actions/prune", s.handlePrune)
	s.mux.HandleFunc("POST /api/actions/clean-downloads", s.handleCleanDownloads)

	s.mux.HandleFunc("GET /api/tasks", s.handleTasks)
	s.mux.HandleFunc("POST /api/tasks/clear", s.handleClearTasks)

	s.registerUVRoutes()

	if assets != nil {
		fileServer := http.FileServer(http.FS(assets))
		s.mux.Handle("/", fileServer)
	}
}

func (s *Server) handleOverview(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 30*time.Second)
	defer cancel()
	writeJSON(w, http.StatusOK, s.client.Overview(ctx))
}

func (s *Server) handleRegistry(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 30*time.Second)
	defer cancel()

	refresh := r.URL.Query().Get("refresh") == "1"
	q := strings.ToLower(strings.TrimSpace(r.URL.Query().Get("q")))

	all, err := s.client.Registry(ctx, refresh)
	if err != nil {
		writeError(w, http.StatusInternalServerError, err.Error())
		return
	}

	const maxLimit = 120
	matched := make([]mise.RegistryTool, 0, min(len(all), maxLimit))
	if q == "" {
		matched = append(matched, all[:min(len(all), maxLimit)]...)
	} else {
		// Rank exact & prefix matches before substring matches.
		var exact, prefix, contains []mise.RegistryTool
		for _, item := range all {
			shortLow := strings.ToLower(item.Short)
			if shortLow == q {
				exact = append(exact, item)
				continue
			}
			if strings.HasPrefix(shortLow, q) {
				prefix = append(prefix, item)
				continue
			}
			if strings.Contains(shortLow, q) ||
				strings.Contains(strings.ToLower(item.Description), q) ||
				containsSlice(item.Aliases, q) ||
				containsSlice(item.Bins, q) {
				contains = append(contains, item)
			}
		}
		for _, group := range [][]mise.RegistryTool{exact, prefix, contains} {
			for _, item := range group {
				matched = append(matched, item)
				if len(matched) >= maxLimit {
					break
				}
			}
			if len(matched) >= maxLimit {
				break
			}
		}
	}

	writeJSON(w, http.StatusOK, map[string]any{
		"total": len(all),
		"items": matched,
	})
}

func containsSlice(items []string, q string) bool {
	for _, it := range items {
		if strings.Contains(strings.ToLower(it), q) {
			return true
		}
	}
	return false
}

func (s *Server) handleRemote(w http.ResponseWriter, r *http.Request) {
	tool := strings.TrimSpace(r.URL.Query().Get("tool"))
	if err := mise.ValidateArg("工具名", tool); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	prerelease := r.URL.Query().Get("prerelease") == "1" || r.URL.Query().Get("prerelease") == "true"
	dir := strings.TrimSpace(r.URL.Query().Get("dir"))

	ctx, cancel := context.WithTimeout(r.Context(), 60*time.Second)
	defer cancel()

	versions, err := s.client.RemoteVersions(ctx, tool, prerelease, dir)
	if err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"tool":     tool,
		"total":    len(versions),
		"versions": versions,
	})
}

func (s *Server) handleState(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{
		"state":       s.store.Snapshot(),
		"can_pick":    s.pickFolder != nil,
		"working_dir": currentWorkingDir(),
		"config_file": s.store.Path(),
	})
}

func currentWorkingDir() string {
	wd, err := os.Getwd()
	if err != nil {
		return ""
	}
	return wd
}

func (s *Server) handleFolder(w http.ResponseWriter, r *http.Request) {
	dir := strings.TrimSpace(r.URL.Query().Get("dir"))
	if dir == "" {
		writeError(w, http.StatusBadRequest, "请提供文件夹路径")
		return
	}
	remember := r.URL.Query().Get("remember") != "0"

	ctx, cancel := context.WithTimeout(r.Context(), 30*time.Second)
	defer cancel()

	status, err := s.client.Folder(ctx, dir)
	if err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}

	var st store.State
	if status.Exists && remember {
		st = s.store.RecordFolder(status.Dir)
	} else {
		st = s.store.Snapshot()
	}

	writeJSON(w, http.StatusOK, map[string]any{
		"folder": status,
		"state":  st,
	})
}

func (s *Server) handlePickFolder(w http.ResponseWriter, r *http.Request) {
	if s.pickFolder == nil {
		writeError(w, http.StatusNotImplemented, "当前运行模式不支持系统文件夹对话框，请直接输入路径")
		return
	}
	var req struct {
		DefaultDir string `json:"default_dir"`
	}
	_ = json.NewDecoder(r.Body).Decode(&req)

	picked, err := s.pickFolder(req.DefaultDir)
	if err != nil {
		writeError(w, http.StatusInternalServerError, err.Error())
		return
	}
	if strings.TrimSpace(picked) == "" {
		writeJSON(w, http.StatusOK, map[string]any{"cancelled": true})
		return
	}

	ctx, cancel := context.WithTimeout(r.Context(), 30*time.Second)
	defer cancel()

	status, err := s.client.Folder(ctx, picked)
	if err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	st := s.store.RecordFolder(status.Dir)
	writeJSON(w, http.StatusOK, map[string]any{
		"cancelled": false,
		"folder":    status,
		"state":     st,
	})
}

func (s *Server) handlePinFolder(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Dir string `json:"dir"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"state": s.store.TogglePin(req.Dir)})
}

func (s *Server) handleRemoveFolder(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Dir string `json:"dir"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"state": s.store.RemoveFolder(req.Dir)})
}

func (s *Server) handleFavoriteTool(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Tool string `json:"tool"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := mise.ValidateArg("工具名", req.Tool); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"state": s.store.ToggleFavoriteTool(req.Tool)})
}

func (s *Server) handleOpenExplorer(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Dir string `json:"dir"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	clean := filepath.Clean(strings.TrimSpace(req.Dir))
	if st, err := os.Stat(clean); err != nil || !st.IsDir() {
		writeError(w, http.StatusBadRequest, "目录不存在")
		return
	}
	if err := openInFileManager(clean); err != nil {
		writeError(w, http.StatusInternalServerError, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"ok": true})
}

func (s *Server) handleUse(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Scope      string `json:"scope"` // "global" or "folder"
		Dir        string `json:"dir"`
		TargetFile string `json:"target_file"` // "auto", "mise.toml", "mise.local.toml", ".tool-versions"
		Tool       string `json:"tool"`
		Version    string `json:"version"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := mise.ValidateArg("工具名", req.Tool); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := mise.ValidateArg("版本号", req.Version); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}

	spec := fmt.Sprintf("%s@%s", strings.TrimSpace(req.Tool), strings.TrimSpace(req.Version))
	var (
		args  []string
		title string
		dir   string
	)

	switch req.Scope {
	case "global":
		args = []string{"use", "--global", spec}
		title = fmt.Sprintf("切换全局默认：%s", spec)
	case "folder":
		cleanDir := filepath.Clean(strings.TrimSpace(req.Dir))
		if st, err := os.Stat(cleanDir); err != nil || !st.IsDir() {
			writeError(w, http.StatusBadRequest, "请先选择有效的文件夹")
			return
		}
		targetPath := mise.ResolveFolderTargetPath(cleanDir, req.TargetFile)
		args = []string{"use", "--path", targetPath, spec}
		dir = cleanDir
		title = fmt.Sprintf("切换目录版本：%s (%s)", spec, filepath.Base(cleanDir))
	default:
		writeError(w, http.StatusBadRequest, "无效的作用域，必须为 global 或 folder")
		return
	}

	cmdText := formatCmd(args)
	task := s.tasks.Start(title, cmdText, dir, func(ctx context.Context, emit func(string)) error {
		return s.client.RunStreaming(ctx, dir, emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleInstall(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Tool    string `json:"tool"`
		Version string `json:"version"`
		Dir     string `json:"dir"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}

	var (
		args  []string
		title string
		dir   string
	)
	if strings.TrimSpace(req.Tool) == "" {
		// Install all missing tools for a selected folder.
		cleanDir := filepath.Clean(strings.TrimSpace(req.Dir))
		if st, err := os.Stat(cleanDir); err != nil || !st.IsDir() {
			writeError(w, http.StatusBadRequest, "请提供工具名或有效目录")
			return
		}
		args = []string{"install"}
		dir = cleanDir
		title = fmt.Sprintf("安装目录缺失工具 (%s)", filepath.Base(cleanDir))
	} else {
		if err := mise.ValidateArg("工具名", req.Tool); err != nil {
			writeError(w, http.StatusBadRequest, err.Error())
			return
		}
		spec := strings.TrimSpace(req.Tool)
		if strings.TrimSpace(req.Version) != "" {
			if err := mise.ValidateArg("版本号", req.Version); err != nil {
				writeError(w, http.StatusBadRequest, err.Error())
				return
			}
			spec = fmt.Sprintf("%s@%s", spec, strings.TrimSpace(req.Version))
		}
		args = []string{"install", spec}
		title = fmt.Sprintf("安装 %s", spec)
	}

	task := s.tasks.Start(title, formatCmd(args), dir, func(ctx context.Context, emit func(string)) error {
		return s.client.RunStreaming(ctx, dir, emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUninstall(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Tool    string `json:"tool"`
		Version string `json:"version"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := mise.ValidateArg("工具名", req.Tool); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := mise.ValidateArg("版本号", req.Version); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	spec := fmt.Sprintf("%s@%s", strings.TrimSpace(req.Tool), strings.TrimSpace(req.Version))
	args := []string{"uninstall", spec}
	task := s.tasks.Start(fmt.Sprintf("卸载 %s", spec), formatCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.client.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUnuse(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Scope      string `json:"scope"`
		Dir        string `json:"dir"`
		TargetFile string `json:"target_file"`
		Tool       string `json:"tool"`
		Prune      bool   `json:"prune"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := mise.ValidateArg("工具名", req.Tool); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}

	tool := strings.TrimSpace(req.Tool)
	args := []string{"unuse"}
	if !req.Prune {
		args = append(args, "--no-prune")
	}

	var (
		title string
		dir   string
	)
	switch req.Scope {
	case "global":
		args = append(args, "--global", tool)
		title = fmt.Sprintf("移除全局配置：%s", tool)
	case "folder":
		cleanDir := filepath.Clean(strings.TrimSpace(req.Dir))
		if st, err := os.Stat(cleanDir); err != nil || !st.IsDir() {
			writeError(w, http.StatusBadRequest, "请先选择有效的文件夹")
			return
		}
		if strings.TrimSpace(req.TargetFile) != "" {
			targetPath := mise.ResolveFolderTargetPath(cleanDir, req.TargetFile)
			args = append(args, "--path", targetPath)
		}
		args = append(args, tool)
		dir = cleanDir
		title = fmt.Sprintf("移除目录配置：%s (%s)", tool, filepath.Base(cleanDir))
	default:
		writeError(w, http.StatusBadRequest, "无效的作用域，必须为 global 或 folder")
		return
	}

	task := s.tasks.Start(title, formatCmd(args), dir, func(ctx context.Context, emit func(string)) error {
		return s.client.RunStreaming(ctx, dir, emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleTrust(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Dir string `json:"dir"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	cleanDir := filepath.Clean(strings.TrimSpace(req.Dir))
	if st, err := os.Stat(cleanDir); err != nil || !st.IsDir() {
		writeError(w, http.StatusBadRequest, "目录不存在")
		return
	}
	args := []string{"trust", cleanDir}
	task := s.tasks.Start(fmt.Sprintf("信任目录：%s", filepath.Base(cleanDir)), formatCmd(args), cleanDir, func(ctx context.Context, emit func(string)) error {
		return s.client.RunStreaming(ctx, cleanDir, emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handlePrune(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Confirm string `json:"confirm"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if strings.TrimSpace(req.Confirm) != "clean all" {
		writeError(w, http.StatusBadRequest, `清理操作需要输入 "clean all" 进行二次确认`)
		return
	}
	args := []string{"prune", "--yes"}
	task := s.tasks.Start("清理未使用的已安装版本", formatCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.client.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleCleanDownloads(w http.ResponseWriter, r *http.Request) {
	task := s.tasks.Start("清理 mise 安装包与残留", "mise cache clear + 清理 downloads / 安装临时残留", "", func(ctx context.Context, emit func(string)) error {
		return s.client.CleanDownloads(ctx, emit)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleTasks(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{
		"tasks": s.tasks.List(),
	})
}

func (s *Server) handleClearTasks(w http.ResponseWriter, r *http.Request) {
	writeJSON(w, http.StatusOK, map[string]any{
		"tasks": s.tasks.ClearFinished(),
	})
}

func formatCmd(args []string) string {
	quoted := make([]string, 0, len(args)+1)
	quoted = append(quoted, "mise")
	for _, a := range args {
		if strings.ContainsAny(a, " \t\"") {
			quoted = append(quoted, fmt.Sprintf("%q", a))
		} else {
			quoted = append(quoted, a)
		}
	}
	return strings.Join(quoted, " ")
}

func decodeJSON(r *http.Request, dst any) error {
	defer r.Body.Close()
	if err := json.NewDecoder(r.Body).Decode(dst); err != nil {
		return errors.New("请求 JSON 格式无效")
	}
	return nil
}

func writeJSON(w http.ResponseWriter, status int, payload any) {
	w.Header().Set("Content-Type", "application/json; charset=utf-8")
	w.Header().Set("Cache-Control", "no-store")
	w.WriteHeader(status)
	_ = json.NewEncoder(w).Encode(payload)
}

func writeError(w http.ResponseWriter, status int, message string) {
	writeJSON(w, status, map[string]any{
		"error": message,
	})
}
