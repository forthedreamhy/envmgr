//go:build windows

package server

import (
	"os/exec"
	"path/filepath"
)

func openInFileManager(dir string) error {
	clean := filepath.Clean(dir)
	return exec.Command("explorer.exe", clean).Start()
}
