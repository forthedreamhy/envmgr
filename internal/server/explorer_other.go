//go:build !windows

package server

import (
	"os/exec"
	"path/filepath"
	"runtime"
)

func openInFileManager(dir string) error {
	clean := filepath.Clean(dir)
	if runtime.GOOS == "darwin" {
		return exec.Command("open", clean).Start()
	}
	return exec.Command("xdg-open", clean).Start()
}
