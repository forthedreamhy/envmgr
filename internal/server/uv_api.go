package server

import (
	"context"
	"fmt"
	"net/http"
	"os"
	"path/filepath"
	"strings"
	"time"

	"github.com/forthedreamhy/envmgr/internal/uv"
)

func (s *Server) registerUVRoutes() {
	s.mux.HandleFunc("GET /api/uv/overview", s.handleUVOverview)
	s.mux.HandleFunc("GET /api/uv/pythons", s.handleUVPythons)
	s.mux.HandleFunc("GET /api/uv/folder", s.handleUVFolder)

	s.mux.HandleFunc("POST /api/uv/python/install", s.handleUVPythonInstall)
	s.mux.HandleFunc("POST /api/uv/python/uninstall", s.handleUVPythonUninstall)
	s.mux.HandleFunc("POST /api/uv/python/pin", s.handleUVPythonPin)
	s.mux.HandleFunc("POST /api/uv/venv", s.handleUVVenv)

	s.mux.HandleFunc("POST /api/uv/tool/install", s.handleUVToolInstall)
	s.mux.HandleFunc("POST /api/uv/tool/upgrade", s.handleUVToolUpgrade)
	s.mux.HandleFunc("POST /api/uv/tool/uninstall", s.handleUVToolUninstall)

	s.mux.HandleFunc("POST /api/uv/cache/prune", s.handleUVCachePrune)
	s.mux.HandleFunc("POST /api/uv/cache/clean", s.handleUVCacheClean)
	s.mux.HandleFunc("POST /api/uv/clean-downloads", s.handleUVCleanDownloads)
}

func (s *Server) handleUVOverview(w http.ResponseWriter, r *http.Request) {
	ctx, cancel := context.WithTimeout(r.Context(), 30*time.Second)
	defer cancel()
	writeJSON(w, http.StatusOK, s.uvClient.Overview(ctx))
}

func (s *Server) handleUVPythons(w http.ResponseWriter, r *http.Request) {
	allVersions := r.URL.Query().Get("all") == "1" || r.URL.Query().Get("all") == "true"
	dir := strings.TrimSpace(r.URL.Query().Get("dir"))

	ctx, cancel := context.WithTimeout(r.Context(), 45*time.Second)
	defer cancel()

	items, err := s.uvClient.PythonCatalog(ctx, allVersions, dir)
	if err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{
		"total": len(items),
		"items": items,
	})
}

func (s *Server) handleUVFolder(w http.ResponseWriter, r *http.Request) {
	dir := strings.TrimSpace(r.URL.Query().Get("dir"))
	if dir == "" {
		writeError(w, http.StatusBadRequest, "请提供文件夹路径")
		return
	}
	ctx, cancel := context.WithTimeout(r.Context(), 20*time.Second)
	defer cancel()

	st, err := s.uvClient.Folder(ctx, dir)
	if err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	writeJSON(w, http.StatusOK, map[string]any{"folder": st})
}

func (s *Server) handleUVPythonInstall(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Version string `json:"version"`
		Default bool   `json:"default"`
		PinDir  string `json:"pin_dir"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := uv.ValidateArg("Python 版本", req.Version); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	ver := strings.TrimSpace(req.Version)
	args := []string{"python", "install"}
	if req.Default {
		args = append(args, "--default")
	}
	args = append(args, ver)

	pinDir := strings.TrimSpace(req.PinDir)
	title := fmt.Sprintf("uv 安装 Python %s", ver)
	if req.Default {
		title = fmt.Sprintf("uv 安装并设为默认 Python %s", ver)
	} else if pinDir != "" {
		title = fmt.Sprintf("uv 安装并应用 Python %s (%s)", ver, filepath.Base(pinDir))
	}

	task := s.tasks.Start(title, formatUVCmd(args), pinDir, func(ctx context.Context, emit func(string)) error {
		if err := s.uvClient.RunStreaming(ctx, "", emit, args...); err != nil {
			return err
		}
		if req.Default {
			emit(fmt.Sprintf("$ uv python pin --global %s", ver))
			_ = s.uvClient.RunStreaming(ctx, "", emit, "python", "pin", "--global", ver)
		}
		if pinDir != "" {
			cleanDir := filepath.Clean(pinDir)
			if st, err := os.Stat(cleanDir); err == nil && st.IsDir() {
				emit(fmt.Sprintf("$ uv python pin %s", ver))
				return s.uvClient.RunStreaming(ctx, cleanDir, emit, "python", "pin", ver)
			}
		}
		return nil
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVPythonUninstall(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Version string `json:"version"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := uv.ValidateArg("Python 版本", req.Version); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	ver := strings.TrimSpace(req.Version)
	args := []string{"python", "uninstall", ver}
	task := s.tasks.Start(fmt.Sprintf("uv 卸载 Python %s", ver), formatUVCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVPythonPin(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Scope   string `json:"scope"` // "global" or "folder"
		Dir     string `json:"dir"`
		Version string `json:"version"`
		Remove  bool   `json:"remove"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if !req.Remove {
		if err := uv.ValidateArg("Python 版本", req.Version); err != nil {
			writeError(w, http.StatusBadRequest, err.Error())
			return
		}
	}

	args := []string{"python", "pin"}
	var (
		dir   string
		title string
	)
	switch req.Scope {
	case "global":
		args = append(args, "--global")
		if req.Remove {
			args = append(args, "--rm")
			title = "uv 移除全局默认 Python Pin"
		} else {
			ver := strings.TrimSpace(req.Version)
			args = append(args, ver)
			title = fmt.Sprintf("uv 切换全局 Python：%s", ver)
		}
	case "folder":
		cleanDir := filepath.Clean(strings.TrimSpace(req.Dir))
		if st, err := os.Stat(cleanDir); err != nil || !st.IsDir() {
			writeError(w, http.StatusBadRequest, "请先选择有效的文件夹")
			return
		}
		dir = cleanDir
		if req.Remove {
			args = append(args, "--rm")
			title = fmt.Sprintf("uv 移除目录 Python Pin (%s)", filepath.Base(cleanDir))
		} else {
			ver := strings.TrimSpace(req.Version)
			args = append(args, ver)
			title = fmt.Sprintf("uv 切换目录 Python：%s (%s)", ver, filepath.Base(cleanDir))
		}
	default:
		writeError(w, http.StatusBadRequest, "无效的作用域，必须为 global 或 folder")
		return
	}

	task := s.tasks.Start(title, formatUVCmd(args), dir, func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, dir, emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVVenv(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Dir     string `json:"dir"`
		Version string `json:"version"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	cleanDir := filepath.Clean(strings.TrimSpace(req.Dir))
	if st, err := os.Stat(cleanDir); err != nil || !st.IsDir() {
		writeError(w, http.StatusBadRequest, "请先选择有效的文件夹")
		return
	}
	args := []string{"venv"}
	ver := strings.TrimSpace(req.Version)
	if ver != "" {
		if err := uv.ValidateArg("Python 版本", ver); err != nil {
			writeError(w, http.StatusBadRequest, err.Error())
			return
		}
		args = append(args, "--python", ver)
	}
	title := fmt.Sprintf("uv 创建虚拟环境 .venv (%s)", filepath.Base(cleanDir))
	task := s.tasks.Start(title, formatUVCmd(args), cleanDir, func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, cleanDir, emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVToolInstall(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Name   string `json:"name"`
		Python string `json:"python"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := uv.ValidateArg("工具包名", req.Name); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	name := strings.TrimSpace(req.Name)
	args := []string{"tool", "install"}
	if py := strings.TrimSpace(req.Python); py != "" {
		if err := uv.ValidateArg("Python 版本", py); err != nil {
			writeError(w, http.StatusBadRequest, err.Error())
			return
		}
		args = append(args, "--python", py)
	}
	args = append(args, name)
	task := s.tasks.Start(fmt.Sprintf("uv 安装全局工具：%s", name), formatUVCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVToolUpgrade(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Name string `json:"name"`
		All  bool   `json:"all"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	var (
		args  []string
		title string
	)
	if req.All {
		args = []string{"tool", "upgrade", "--all"}
		title = "uv 升级全部全局工具"
	} else {
		if err := uv.ValidateArg("工具包名", req.Name); err != nil {
			writeError(w, http.StatusBadRequest, err.Error())
			return
		}
		name := strings.TrimSpace(req.Name)
		args = []string{"tool", "upgrade", name}
		title = fmt.Sprintf("uv 升级全局工具：%s", name)
	}
	task := s.tasks.Start(title, formatUVCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVToolUninstall(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Name string `json:"name"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if err := uv.ValidateArg("工具包名", req.Name); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	name := strings.TrimSpace(req.Name)
	args := []string{"tool", "uninstall", name}
	task := s.tasks.Start(fmt.Sprintf("uv 卸载全局工具：%s", name), formatUVCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVCachePrune(w http.ResponseWriter, r *http.Request) {
	args := []string{"cache", "prune"}
	task := s.tasks.Start("uv 清理悬空缓存", formatUVCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVCacheClean(w http.ResponseWriter, r *http.Request) {
	var req struct {
		Confirm string `json:"confirm"`
	}
	if err := decodeJSON(r, &req); err != nil {
		writeError(w, http.StatusBadRequest, err.Error())
		return
	}
	if strings.TrimSpace(req.Confirm) != "clean all" {
		writeError(w, http.StatusBadRequest, `清空 uv 缓存需要输入 "clean all" 进行确认`)
		return
	}
	args := []string{"cache", "clean"}
	task := s.tasks.Start("uv 清空全部缓存", formatUVCmd(args), "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.RunStreaming(ctx, "", emit, args...)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func (s *Server) handleUVCleanDownloads(w http.ResponseWriter, r *http.Request) {
	task := s.tasks.Start("清理 uv 安装包与残留", "uv cache clean + 清理 .temp 安装残留", "", func(ctx context.Context, emit func(string)) error {
		return s.uvClient.CleanDownloads(ctx, emit)
	})
	writeJSON(w, http.StatusAccepted, task)
}

func formatUVCmd(args []string) string {
	quoted := make([]string, 0, len(args)+1)
	quoted = append(quoted, "uv")
	for _, a := range args {
		if strings.ContainsAny(a, " \t\"") {
			quoted = append(quoted, fmt.Sprintf("%q", a))
		} else {
			quoted = append(quoted, a)
		}
	}
	return strings.Join(quoted, " ")
}
