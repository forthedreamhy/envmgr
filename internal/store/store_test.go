package store

import (
	"os"
	"path/filepath"
	"testing"
)

func TestStoreRecentFoldersLifecycle(t *testing.T) {
	stateFile := filepath.Join(t.TempDir(), ConfigFileName)
	st := New(stateFile)

	dirA := filepath.Join(t.TempDir(), "project-a")
	dirB := filepath.Join(t.TempDir(), "project-b")

	st.RecordFolder(dirA)
	st.RecordFolder(dirB)

	snap := st.Snapshot()
	if snap.LastFolder != dirB {
		t.Fatalf("expected last folder %q, got %q", dirB, snap.LastFolder)
	}
	if len(snap.RecentFolders) != 2 || snap.RecentFolders[0].Path != dirB {
		t.Fatalf("unexpected order: %+v", snap.RecentFolders)
	}

	// Pinning dirA puts it ahead of unpinned dirB.
	snap = st.TogglePin(dirA)
	if !snap.RecentFolders[0].Pinned || snap.RecentFolders[0].Path != dirA {
		t.Fatalf("expected pinned dirA first, got %+v", snap.RecentFolders)
	}

	// Reload from disk preserves state.
	reloaded := New(stateFile).Snapshot()
	if len(reloaded.RecentFolders) != 2 || !reloaded.RecentFolders[0].Pinned {
		t.Fatalf("reload did not preserve state: %+v", reloaded)
	}

	// Removing last folder falls back to remaining entry.
	snap = st.RemoveFolder(dirB)
	if len(snap.RecentFolders) != 1 || snap.LastFolder != dirA {
		t.Fatalf("unexpected state after removal: %+v", snap)
	}

	// Favorite tools toggle and persist in most-recently-favorited order.
	snap = st.ToggleFavoriteTool("node")
	snap = st.ToggleFavoriteTool("go")
	if len(snap.FavoriteTools) != 2 || snap.FavoriteTools[0] != "go" || snap.FavoriteTools[1] != "node" {
		t.Fatalf("unexpected favorites order: %+v", snap.FavoriteTools)
	}
	reloadedFav := New(stateFile).Snapshot()
	if len(reloadedFav.FavoriteTools) != 2 || reloadedFav.FavoriteTools[0] != "go" {
		t.Fatalf("reload did not preserve favorite tools: %+v", reloadedFav.FavoriteTools)
	}
	snap = st.ToggleFavoriteTool("go")
	if len(snap.FavoriteTools) != 1 || snap.FavoriteTools[0] != "node" {
		t.Fatalf("expected 'go' removed from favorites, got %+v", snap.FavoriteTools)
	}
}

func TestNewInDirCreatesConfigFileNextToExe(t *testing.T) {
	exeDir := t.TempDir()
	st := NewInDir(exeDir)

	cfgPath := filepath.Join(exeDir, ConfigFileName)
	if st.Path() != cfgPath {
		t.Fatalf("expected path %q, got %q", cfgPath, st.Path())
	}
	if _, err := os.Stat(cfgPath); err != nil {
		t.Fatalf("expected %s to be created on first run: %v", ConfigFileName, err)
	}

	st.ToggleFavoriteTool("maven")
	entries, err := os.ReadDir(exeDir)
	if err != nil {
		t.Fatalf("read exeDir failed: %v", err)
	}
	if len(entries) != 1 || entries[0].Name() != ConfigFileName {
		t.Fatalf("expected only %s in exeDir, got %d entries", ConfigFileName, len(entries))
	}

	reloaded := NewInDir(exeDir).Snapshot()
	if len(reloaded.FavoriteTools) != 1 || reloaded.FavoriteTools[0] != "maven" {
		t.Fatalf("expected reloaded favorite tools, got %+v", reloaded)
	}
}
