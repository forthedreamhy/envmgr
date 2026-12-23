//go:build !windows

package uv

import "os/exec"

func configureCmd(cmd *exec.Cmd) {}
