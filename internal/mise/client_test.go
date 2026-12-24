package mise

import (
	"os"
	"path/filepath"
	"testing"
)

func TestParseLSJSON(t *testing.T) {
	globalDir := filepath.Join(`C:\Users\Demo\.config\mise`)
	raw := `{
		"node": [
			{
				"version": "20.18.0",
				"requested_version": "20",
				"install_path": "C:\\Users\\Demo\\AppData\\Local\\mise\\installs\\node\\20.18.0",
				"source": {"type": "mise.toml", "path": "C:\\Users\\Demo\\.config\\mise\\config.toml"},
				"installed": true,
				"active": true
			},
			{
				"version": "22.12.0",
				"requested_version": "22",
				"install_path": "C:\\Users\\Demo\\AppData\\Local\\mise\\installs\\node\\22.12.0",
				"source": {"type": "mise.toml", "path": "D:\\Workspace\\app\\mise.toml"},
				"installed": false,
				"active": false
			}
		],
		"go": [
			{
				"version": "1.24.2",
				"requested_version": "1.24",
				"installed": true,
				"active": true
			}
		]
	}`

	items, err := ParseLSJSON(raw, globalDir)
	if err != nil {
		t.Fatalf("ParseLSJSON failed: %v", err)
	}
	if len(items) != 3 {
		t.Fatalf("expected 3 items, got %d", len(items))
	}
	// Sorted alphabetically by tool ("go" before "node"), then descending version.
	if items[0].Tool != "go" {
		t.Fatalf("expected first tool 'go', got %q", items[0].Tool)
	}
	if items[1].Tool != "node" || items[1].Version != "22.12.0" {
		t.Fatalf("expected second item node@22.12.0, got %s@%s", items[1].Tool, items[1].Version)
	}
	if items[1].IsGlobal {
		t.Fatalf("project mise.toml should not be flagged as global")
	}
	if !items[2].IsGlobal {
		t.Fatalf("global config.toml should be flagged as global")
	}
}

func TestParseRemoteVersions(t *testing.T) {
	raw := `[{"version":"20.0.0","created_at":"2023-04-18T00:00:00Z"},{"version":"22.14.0","created_at":"2025-02-11T00:00:00Z"}]`
	vers, err := ParseRemoteVersions(raw)
	if err != nil {
		t.Fatalf("ParseRemoteVersions failed: %v", err)
	}
	if len(vers) != 2 || vers[0].Version != "22.14.0" || vers[1].Version != "20.0.0" {
		t.Fatalf("expected newest-first order, got %+v", vers)
	}

	plain := "1.22.0\n1.23.0\n1.24.0\n"
	plainVers, err := ParseRemoteVersions(plain)
	if err != nil {
		t.Fatalf("plain fallback failed: %v", err)
	}
	if len(plainVers) != 3 || plainVers[0].Version != "1.24.0" {
		t.Fatalf("unexpected plain fallback result: %+v", plainVers)
	}
}

func TestResolveFolderTargetPath(t *testing.T) {
	tmp := t.TempDir()
	// Default creates mise.toml when none exists.
	got := ResolveFolderTargetPath(tmp, "auto")
	want := filepath.Join(tmp, "mise.toml")
	if got != want {
		t.Fatalf("got %q, want %q", got, want)
	}

	// Prefers existing .tool-versions when auto is chosen.
	tv := filepath.Join(tmp, ".tool-versions")
	if err := os.WriteFile(tv, []byte("node 22\n"), 0o644); err != nil {
		t.Fatal(err)
	}
	got = ResolveFolderTargetPath(tmp, "auto")
	if got != tv {
		t.Fatalf("expected existing .tool-versions %q, got %q", tv, got)
	}

	// Explicit mise.local.toml overrides auto detection.
	got = ResolveFolderTargetPath(tmp, "mise.local.toml")
	if got != filepath.Join(tmp, "mise.local.toml") {
		t.Fatalf("expected mise.local.toml, got %q", got)
	}
}

func TestValidateArgAndStripANSI(t *testing.T) {
	if err := ValidateArg("工具", "--global"); err == nil {
		t.Fatalf("expected flag-like arg to fail validation")
	}
	if err := ValidateArg("工具", "aqua:jqlang/jq"); err != nil {
		t.Fatalf("expected valid backend tool, got %v", err)
	}
	clean := StripANSI("\x1b[32mnode@22.0.0\x1b[0m installed")
	if clean != "node@22.0.0 installed" {
		t.Fatalf("unexpected stripped string: %q", clean)
	}
}

func TestCleanDirContentsAndTempEntries(t *testing.T) {
	root := t.TempDir()

	// 1. downloads directory cleanup removes archives and subdirs while preserving downloads itself.
	downloadsDir := filepath.Join(root, "downloads")
	nodeDlDir := filepath.Join(downloadsDir, "node", "22.14.0")
	if err := os.MkdirAll(nodeDlDir, 0o755); err != nil {
		t.Fatal(err)
	}
	payload := []byte("installer-archive-bytes")
	if err := os.WriteFile(filepath.Join(nodeDlDir, "node.zip"), payload, 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.MkdirAll(filepath.Join(downloadsDir, "go"), 0o755); err != nil {
		t.Fatal(err)
	}

	removed, freed, warns := CleanDirContents(downloadsDir)
	if len(warns) != 0 {
		t.Fatalf("unexpected warnings: %v", warns)
	}
	if removed != 2 {
		t.Fatalf("expected 2 top-level entries removed, got %d", removed)
	}
	if freed != int64(len(payload)) {
		t.Fatalf("expected freed=%d, got %d", len(payload), freed)
	}
	if st, err := os.Stat(downloadsDir); err != nil || !st.IsDir() {
		t.Fatalf("expected downloads directory to remain intact")
	}
	if entries, err := os.ReadDir(downloadsDir); err != nil || len(entries) != 0 {
		t.Fatalf("expected downloads directory to be empty, got %d entries (err=%v)", len(entries), err)
	}

	// 2. installs directory temp cleanup removes only explicit temp/incomplete leftovers.
	installsDir := filepath.Join(root, "installs")
	keepVersionDir := filepath.Join(installsDir, "node", "22.14.0")
	if err := os.MkdirAll(keepVersionDir, 0o755); err != nil {
		t.Fatal(err)
	}
	keepFiles := []string{
		filepath.Join(installsDir, ".mise-installs.toml"),
		filepath.Join(installsDir, "node", ".mise.backend.toml"),
		filepath.Join(keepVersionDir, "node.exe"),
	}
	for _, p := range keepFiles {
		if err := os.WriteFile(p, []byte("keep"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	tmpDir := filepath.Join(installsDir, "node", ".tmp-extract")
	if err := os.MkdirAll(tmpDir, 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(tmpDir, "part.bin"), []byte("12345"), 0o644); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(installsDir, ".incomplete-go"), []byte("123"), 0o644); err != nil {
		t.Fatal(err)
	}

	rmTmp, freedTmp, tmpWarns := CleanTempEntries(installsDir, 1)
	if len(tmpWarns) != 0 {
		t.Fatalf("unexpected temp warnings: %v", tmpWarns)
	}
	if rmTmp != 2 || freedTmp != 8 {
		t.Fatalf("expected 2 temp entries / 8 bytes removed, got %d / %d", rmTmp, freedTmp)
	}
	for _, p := range keepFiles {
		if _, err := os.Stat(p); err != nil {
			t.Fatalf("expected %s to remain untouched, got err=%v", p, err)
		}
	}
}
