package uv

import (
	"os"
	"path/filepath"
	"testing"
)

func TestParsePythonListJSON(t *testing.T) {
	raw := `[
		{
			"key": "cpython-3.14.0a1-windows-x86_64-none",
			"version": "3.14.0a1",
			"version_parts": {"major": 3, "minor": 14, "patch": 0},
			"path": null,
			"symlink": null,
			"url": "https://example.com/3.14.0a1.tar.gz",
			"os": "windows",
			"variant": "default",
			"implementation": "cpython",
			"arch": "x86_64",
			"libc": "none"
		},
		{
			"key": "cpython-3.12.16-windows-x86_64-none",
			"version": "3.12.16",
			"version_parts": {"major": 3, "minor": 12, "patch": 16},
			"path": "C:\\uv\\python\\3.12.16\\python.exe",
			"symlink": null,
			"url": null,
			"os": "windows",
			"variant": "default",
			"implementation": "cpython",
			"arch": "x86_64",
			"libc": "none"
		}
	]`

	items, err := ParsePythonListJSON(raw)
	if err != nil {
		t.Fatalf("ParsePythonListJSON failed: %v", err)
	}
	if len(items) != 2 {
		t.Fatalf("expected 2 entries, got %d", len(items))
	}
	if !items[0].IsPrerelease || items[0].Installed {
		t.Fatalf("expected 3.14.0a1 to be prerelease and not installed: %+v", items[0])
	}
	if items[1].IsPrerelease || !items[1].Installed {
		t.Fatalf("expected 3.12.16 to be stable and installed: %+v", items[1])
	}
	if !matchesPin(items[1], "3.12") || !matchesPin(items[1], "3.12.16") {
		t.Fatalf("expected 3.12 and 3.12.16 to match pin")
	}
}

func TestParsePythonListJSONDeduplicatesShimsAndCopies(t *testing.T) {
	raw := `[
		{
			"key": "cpython-3.14.11-windows-x86_64-none",
			"version": "3.14.11",
			"version_parts": {"major": 3, "minor": 14, "patch": 11},
			"path": "D:\\Software\\Scoop\\scoop\\persist\\uv\\python\\shims\\python3.exe",
			"symlink": null,
			"url": null,
			"os": "windows",
			"variant": "default",
			"implementation": "cpython",
			"arch": "x86_64",
			"libc": "none"
		},
		{
			"key": "cpython-3.14.11-windows-x86_64-none",
			"version": "3.14.11",
			"version_parts": {"major": 3, "minor": 14, "patch": 11},
			"path": "D:\\Software\\Scoop\\scoop\\persist\\uv\\python\\versions\\cpython-3.14.11-windows-x86_64-none\\python.exe",
			"symlink": null,
			"url": null,
			"os": "windows",
			"variant": "default",
			"implementation": "cpython",
			"arch": "x86_64",
			"libc": "none"
		},
		{
			"key": "cpython-3.14.11-windows-x86_64-none",
			"version": "3.14.11",
			"version_parts": {"major": 3, "minor": 14, "patch": 11},
			"path": null,
			"symlink": null,
			"url": "https://example.com/cpython-3.14.11.tar.gz",
			"os": "windows",
			"variant": "default",
			"implementation": "cpython",
			"arch": "x86_64",
			"libc": "none"
		}
	]`

	items, err := ParsePythonListJSON(raw)
	if err != nil {
		t.Fatalf("ParsePythonListJSON failed: %v", err)
	}
	if len(items) != 1 {
		t.Fatalf("expected 1 deduplicated entry, got %d: %+v", len(items), items)
	}
	got := items[0]
	wantPath := `D:\Software\Scoop\scoop\persist\uv\python\versions\cpython-3.14.11-windows-x86_64-none\python.exe`
	if got.Path != wantPath {
		t.Fatalf("expected non-shim path %q, got %q", wantPath, got.Path)
	}
	if !got.Installed || got.URL != "https://example.com/cpython-3.14.11.tar.gz" {
		t.Fatalf("expected installed entry with preserved URL, got %+v", got)
	}
}

func TestParseToolList(t *testing.T) {
	raw := "ruff v0.8.4 [python 3.12.16]\n- ruff.exe\nhttpie v3.2.4\n- http.exe\n- https.exe\n"
	tools := ParseToolList(raw)
	if len(tools) != 2 {
		t.Fatalf("expected 2 tools, got %d", len(tools))
	}
	if tools[0].Name != "ruff" || tools[0].Version != "0.8.4" || tools[0].Python != "3.12.16" || len(tools[0].Executables) != 1 {
		t.Fatalf("unexpected first tool: %+v", tools[0])
	}
	if tools[1].Name != "httpie" || len(tools[1].Executables) != 2 {
		t.Fatalf("unexpected second tool: %+v", tools[1])
	}
	if len(ParseToolList("No tools installed\n")) != 0 {
		t.Fatalf("expected empty list for 'No tools installed'")
	}
}

func TestCleanDirContentsAndTempEntries(t *testing.T) {
	pyDir := t.TempDir()
	tempDir := filepath.Join(pyDir, ".temp")
	if err := os.MkdirAll(filepath.Join(tempDir, "cpython-staging"), 0o755); err != nil {
		t.Fatal(err)
	}
	if err := os.WriteFile(filepath.Join(tempDir, "cpython-staging", "archive.tar.gz"), []byte("abcdef"), 0o644); err != nil {
		t.Fatal(err)
	}

	keepDir := filepath.Join(pyDir, "cpython-3.14.11-windows-x86_64-none")
	if err := os.MkdirAll(keepDir, 0o755); err != nil {
		t.Fatal(err)
	}
	keepFiles := []string{
		filepath.Join(pyDir, ".gitignore"),
		filepath.Join(pyDir, ".lock"),
		filepath.Join(keepDir, "python.exe"),
	}
	for _, p := range keepFiles {
		if err := os.WriteFile(p, []byte("keep"), 0o644); err != nil {
			t.Fatal(err)
		}
	}
	if err := os.WriteFile(filepath.Join(pyDir, ".tmp-python.download"), []byte("1234"), 0o644); err != nil {
		t.Fatal(err)
	}

	rm, freed, warns := CleanDirContents(tempDir)
	if len(warns) != 0 || rm != 1 || freed != 6 {
		t.Fatalf("unexpected .temp clean result: rm=%d freed=%d warns=%v", rm, freed, warns)
	}
	if st, err := os.Stat(tempDir); err != nil || !st.IsDir() {
		t.Fatalf("expected .temp dir itself to remain")
	}

	rmTmp, freedTmp, tmpWarns := CleanTempEntries(pyDir)
	if len(tmpWarns) != 0 || rmTmp != 1 || freedTmp != 4 {
		t.Fatalf("unexpected temp entries result: rm=%d freed=%d warns=%v", rmTmp, freedTmp, tmpWarns)
	}
	for _, p := range keepFiles {
		if _, err := os.Stat(p); err != nil {
			t.Fatalf("expected %s to remain untouched: %v", p, err)
		}
	}
}
