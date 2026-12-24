package server

import (
	"bytes"
	"encoding/json"
	"net/http"
	"net/http/httptest"
	"net/url"
	"os/exec"
	"path/filepath"
	"testing"
	"time"

	"github.com/forthedreamhy/envmgr/internal/mise"
	"github.com/forthedreamhy/envmgr/internal/store"
	"github.com/forthedreamhy/envmgr/internal/tasks"
	"github.com/forthedreamhy/envmgr/internal/uv"
)

func TestAPIRoutesValidationAndState(t *testing.T) {
	st := store.New(filepath.Join(t.TempDir(), "state.json"))
	tm := tasks.NewManager()
	client := mise.NewClient()
	uvClient := uv.NewClient()
	srv := New(client, uvClient, st, tm, nil, nil)

	// GET /api/state
	rec := httptest.NewRecorder()
	srv.ServeHTTP(rec, httptest.NewRequest(http.MethodGet, "/api/state", nil))
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 from /api/state, got %d", rec.Code)
	}

	// POST /api/actions/use rejects flag injection
	body := bytes.NewBufferString(`{"scope":"global","tool":"--evil","version":"22"}`)
	rec = httptest.NewRecorder()
	srv.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/api/actions/use", body))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 for invalid tool name, got %d", rec.Code)
	}

	// GET /api/folder with non-existent dir does not require local mise binary
	missingDir := filepath.Join(t.TempDir(), "does-not-exist")
	rec = httptest.NewRecorder()
	req := httptest.NewRequest(http.MethodGet, "/api/folder?dir="+url.QueryEscape(missingDir), nil)
	srv.ServeHTTP(rec, req)
	if rec.Code != http.StatusOK {
		t.Fatalf("expected 200 for non-existent folder, got %d: %s", rec.Code, rec.Body.String())
	}
	var missingResp struct {
		Folder mise.FolderStatus `json:"folder"`
	}
	if err := json.Unmarshal(rec.Body.Bytes(), &missingResp); err != nil {
		t.Fatalf("decode missing folder response failed: %v", err)
	}
	if missingResp.Folder.Exists {
		t.Fatalf("expected non-existent folder to have exists=false")
	}

	// GET /api/folder with real temp dir when mise is available
	t.Run("real_folder_with_mise", func(t *testing.T) {
		if _, err := exec.LookPath("mise"); err != nil {
			t.Skip("mise not installed in test environment")
		}
		tmpDir := t.TempDir()
		rec := httptest.NewRecorder()
		req := httptest.NewRequest(http.MethodGet, "/api/folder?dir="+url.QueryEscape(tmpDir), nil)
		srv.ServeHTTP(rec, req)
		if rec.Code != http.StatusOK {
			t.Fatalf("expected 200 from /api/folder, got %d: %s", rec.Code, rec.Body.String())
		}
		var resp struct {
			Folder mise.FolderStatus `json:"folder"`
		}
		if err := json.Unmarshal(rec.Body.Bytes(), &resp); err != nil {
			t.Fatalf("decode folder response failed: %v", err)
		}
		if !resp.Folder.Exists {
			t.Fatalf("expected temp folder to exist")
		}
	})

	// POST /api/actions/prune requires exact "clean all" confirmation
	rec = httptest.NewRecorder()
	srv.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/api/actions/prune", bytes.NewBufferString(`{"confirm":"wrong"}`)))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 when prune confirmation is invalid, got %d", rec.Code)
	}

	// POST /api/uv/cache/clean requires exact "clean all" confirmation
	rec = httptest.NewRecorder()
	srv.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, "/api/uv/cache/clean", bytes.NewBufferString(`{"confirm":"no"}`)))
	if rec.Code != http.StatusBadRequest {
		t.Fatalf("expected 400 when uv cache clean confirmation is invalid, got %d", rec.Code)
	}
}

func TestCleanDownloadsRoutesAccepted(t *testing.T) {
	tmp := t.TempDir()
	st := store.New(filepath.Join(tmp, "state.json"))
	tm := tasks.NewManager()
	// Use nonexistent binary paths so the async tasks exit cleanly without touching host mise/uv caches.
	client := mise.NewClientWithBinary(filepath.Join(tmp, "missing-mise"))
	uvClient := uv.NewClientWithBinary(filepath.Join(tmp, "missing-uv"))
	srv := New(client, uvClient, st, tm, nil, nil)

	waitTaskDone := func(id string) {
		deadline := time.Now().Add(3 * time.Second)
		for time.Now().Before(deadline) {
			if tk, ok := tm.Get(id); ok && tk.Status != tasks.StatusRunning {
				return
			}
			time.Sleep(10 * time.Millisecond)
		}
		t.Fatalf("task %s did not finish in time", id)
	}

	for _, tc := range []struct {
		endpoint string
		wantName string
	}{
		{endpoint: "/api/actions/clean-downloads", wantName: "清理 mise 安装包与残留"},
		{endpoint: "/api/uv/clean-downloads", wantName: "清理 uv 安装包与残留"},
	} {
		rec := httptest.NewRecorder()
		srv.ServeHTTP(rec, httptest.NewRequest(http.MethodPost, tc.endpoint, nil))
		if rec.Code != http.StatusAccepted {
			t.Fatalf("%s expected 202, got %d: %s", tc.endpoint, rec.Code, rec.Body.String())
		}
		var task tasks.Task
		if err := json.Unmarshal(rec.Body.Bytes(), &task); err != nil {
			t.Fatalf("%s decode task failed: %v", tc.endpoint, err)
		}
		if task.ID == "" || task.Title != tc.wantName {
			t.Fatalf("%s unexpected task: %+v", tc.endpoint, task)
		}
		waitTaskDone(task.ID)
	}
}
