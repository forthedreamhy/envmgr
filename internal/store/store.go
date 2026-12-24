package store

import (
	"encoding/json"
	"os"
	"path/filepath"
	"runtime"
	"slices"
	"strings"
	"sync"
	"time"
)

const (
	maxRecentFolders = 20
	ConfigFileName   = "envmgr-config.json"
)

// FolderEntry represents a remembered project directory.
type FolderEntry struct {
	Path       string    `json:"path"`
	Name       string    `json:"name"`
	Pinned     bool      `json:"pinned"`
	LastOpened time.Time `json:"last_opened"`
}

// State is the persisted user state for envmgr.
type State struct {
	LastFolder    string        `json:"last_folder"`
	RecentFolders []FolderEntry `json:"recent_folders"`
	FavoriteTools []string      `json:"favorite_tools"`
}

// Store persists UI state to envmgr-config.json next to the executable.
type Store struct {
	mu   sync.RWMutex
	path string
	data State
}

// NewDefault opens envmgr-config.json in the executable's directory, creating it on first startup.
func NewDefault() *Store {
	return NewInDir(executableDir())
}

// NewInDir opens (or initializes on first run) envmgr-config.json inside dir.
func NewInDir(dir string) *Store {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	if cleanDir == "" || cleanDir == "." {
		cleanDir = "."
	}
	if abs, err := filepath.Abs(cleanDir); err == nil {
		cleanDir = abs
	}
	cfgPath := filepath.Join(cleanDir, ConfigFileName)
	s := New(cfgPath)
	if _, err := os.Stat(cfgPath); os.IsNotExist(err) {
		s.mu.Lock()
		s.saveLocked()
		s.mu.Unlock()
	}
	return s
}

func executableDir() string {
	if exe, err := os.Executable(); err == nil && strings.TrimSpace(exe) != "" {
		if resolved, rerr := filepath.EvalSymlinks(exe); rerr == nil && resolved != "" {
			exe = resolved
		}
		return filepath.Dir(exe)
	}
	if wd, err := os.Getwd(); err == nil && strings.TrimSpace(wd) != "" {
		return wd
	}
	return "."
}

// New opens a state store at a specific JSON file path.
func New(path string) *Store {
	s := &Store{
		path: filepath.Clean(strings.TrimSpace(path)),
		data: State{
			RecentFolders: []FolderEntry{},
			FavoriteTools: []string{},
		},
	}
	s.load()
	return s
}

// Path returns the full path of envmgr-config.json.
func (s *Store) Path() string {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.path
}

func (s *Store) load() {
	raw, err := os.ReadFile(s.path)
	if err != nil {
		return
	}
	var st State
	if json.Unmarshal(raw, &st) == nil {
		if st.RecentFolders == nil {
			st.RecentFolders = []FolderEntry{}
		}
		if st.FavoriteTools == nil {
			st.FavoriteTools = []string{}
		}
		s.data = st
	}
}

func (s *Store) saveLocked() {
	if err := os.MkdirAll(filepath.Dir(s.path), 0o755); err != nil {
		return
	}
	raw, err := json.MarshalIndent(s.data, "", "  ")
	if err != nil {
		return
	}
	_ = os.WriteFile(s.path, append(raw, '\n'), 0o644)
}

// Snapshot returns a safe copy of current persisted state.
func (s *Store) Snapshot() State {
	s.mu.RLock()
	defer s.mu.RUnlock()
	return s.snapshotLocked()
}

func (s *Store) snapshotLocked() State {
	return State{
		LastFolder:    s.data.LastFolder,
		RecentFolders: slices.Clone(s.data.RecentFolders),
		FavoriteTools: slices.Clone(s.data.FavoriteTools),
	}
}

// ToggleFavoriteTool adds or removes a tool from favorites (most recently favorited first).
func (s *Store) ToggleFavoriteTool(tool string) State {
	clean := strings.TrimSpace(tool)
	if clean == "" {
		return s.Snapshot()
	}
	s.mu.Lock()
	defer s.mu.Unlock()

	found := false
	next := make([]string, 0, len(s.data.FavoriteTools)+1)
	for _, existing := range s.data.FavoriteTools {
		if strings.EqualFold(existing, clean) {
			found = true
			continue
		}
		next = append(next, existing)
	}
	if !found {
		next = append([]string{clean}, next...)
	}
	s.data.FavoriteTools = next
	s.saveLocked()
	return s.snapshotLocked()
}

// RecordFolder marks a folder as the active and most recently used directory.
func (s *Store) RecordFolder(dir string) State {
	clean := filepath.Clean(strings.TrimSpace(dir))
	if clean == "" || clean == "." {
		return s.Snapshot()
	}

	s.mu.Lock()
	defer s.mu.Unlock()

	s.data.LastFolder = clean
	pinned := false
	filtered := make([]FolderEntry, 0, len(s.data.RecentFolders)+1)
	for _, entry := range s.data.RecentFolders {
		if sameFolder(entry.Path, clean) {
			pinned = entry.Pinned
			continue
		}
		filtered = append(filtered, entry)
	}

	name := filepath.Base(clean)
	if name == "" || name == "." || name == string(filepath.Separator) {
		name = clean
	}
	entry := FolderEntry{
		Path:       clean,
		Name:       name,
		Pinned:     pinned,
		LastOpened: time.Now(),
	}
	s.data.RecentFolders = append([]FolderEntry{entry}, filtered...)
	sortFolders(s.data.RecentFolders)
	if len(s.data.RecentFolders) > maxRecentFolders {
		s.data.RecentFolders = s.data.RecentFolders[:maxRecentFolders]
	}
	s.saveLocked()
	return s.snapshotLocked()
}

// TogglePin toggles the pinned status of a folder in recent history.
func (s *Store) TogglePin(dir string) State {
	clean := filepath.Clean(strings.TrimSpace(dir))
	s.mu.Lock()
	defer s.mu.Unlock()
	for i := range s.data.RecentFolders {
		if sameFolder(s.data.RecentFolders[i].Path, clean) {
			s.data.RecentFolders[i].Pinned = !s.data.RecentFolders[i].Pinned
			break
		}
	}
	sortFolders(s.data.RecentFolders)
	s.saveLocked()
	return s.snapshotLocked()
}

// RemoveFolder deletes a folder from recent history.
func (s *Store) RemoveFolder(dir string) State {
	clean := filepath.Clean(strings.TrimSpace(dir))
	s.mu.Lock()
	defer s.mu.Unlock()
	filtered := make([]FolderEntry, 0, len(s.data.RecentFolders))
	for _, entry := range s.data.RecentFolders {
		if sameFolder(entry.Path, clean) {
			continue
		}
		filtered = append(filtered, entry)
	}
	s.data.RecentFolders = filtered
	if sameFolder(s.data.LastFolder, clean) {
		if len(filtered) > 0 {
			s.data.LastFolder = filtered[0].Path
		} else {
			s.data.LastFolder = ""
		}
	}
	s.saveLocked()
	return s.snapshotLocked()
}

func sortFolders(items []FolderEntry) {
	slices.SortStableFunc(items, func(a, b FolderEntry) int {
		if a.Pinned != b.Pinned {
			if a.Pinned {
				return -1
			}
			return 1
		}
		if a.LastOpened.After(b.LastOpened) {
			return -1
		}
		if a.LastOpened.Before(b.LastOpened) {
			return 1
		}
		return 0
	})
}

func sameFolder(a, b string) bool {
	ca := filepath.Clean(a)
	cb := filepath.Clean(b)
	if runtime.GOOS == "windows" {
		return strings.EqualFold(ca, cb)
	}
	return ca == cb
}
