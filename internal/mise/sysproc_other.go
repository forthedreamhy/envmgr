//go:build !windows

package mise

import "os/exec"

func configureCmd(cmd *exec.Cmd) {}
