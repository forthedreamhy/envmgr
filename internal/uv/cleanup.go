package uv

import (
	"context"
	"fmt"
	"io/fs"
	"os"
	"path/filepath"
	"strings"
)

// CleanDirContents removes all files and subdirectories directly inside dir while keeping dir itself.
// It never follows symlinks when computing sizes or removing entries.
func CleanDirContents(dir string) (removed int, freed int64, warnings []string) {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	if cleanDir == "" || cleanDir == "." {
		return 0, 0, nil
	}
	st, err := os.Lstat(cleanDir)
	if err != nil || !st.IsDir() || st.Mode()&os.ModeSymlink != 0 {
		return 0, 0, nil
	}

	entries, err := os.ReadDir(cleanDir)
	if err != nil {
		return 0, 0, []string{fmt.Sprintf("读取目录 %s 失败: %v", cleanDir, err)}
	}

	for _, entry := range entries {
		target := filepath.Join(cleanDir, entry.Name())
		size := measurePathBytes(target)
		if err := os.RemoveAll(target); err != nil {
			warnings = append(warnings, fmt.Sprintf("跳过无法删除项 %s: %v", target, err))
			continue
		}
		removed++
		freed += size
	}
	return removed, freed, warnings
}

// CleanTempEntries removes explicit temporary or partial download leftovers directly inside dir.
func CleanTempEntries(dir string) (removed int, freed int64, warnings []string) {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	if cleanDir == "" || cleanDir == "." {
		return 0, 0, nil
	}
	st, err := os.Lstat(cleanDir)
	if err != nil || !st.IsDir() || st.Mode()&os.ModeSymlink != 0 {
		return 0, 0, nil
	}

	entries, err := os.ReadDir(cleanDir)
	if err != nil {
		return 0, 0, []string{fmt.Sprintf("扫描目录 %s 失败: %v", cleanDir, err)}
	}
	for _, entry := range entries {
		name := entry.Name()
		if !isTempLeftoverName(name) {
			continue
		}
		target := filepath.Join(cleanDir, name)
		size := measurePathBytes(target)
		if err := os.RemoveAll(target); err != nil {
			warnings = append(warnings, fmt.Sprintf("跳过无法删除的临时残留 %s: %v", target, err))
			continue
		}
		removed++
		freed += size
	}
	return removed, freed, warnings
}

func isTempLeftoverName(name string) bool {
	low := strings.ToLower(strings.TrimSpace(name))
	if low == "" {
		return false
	}
	return strings.HasPrefix(low, ".tmp") ||
		strings.HasPrefix(low, ".incomplete") ||
		strings.HasSuffix(low, ".tmp") ||
		strings.HasSuffix(low, ".partial") ||
		strings.HasSuffix(low, ".download")
}

func measurePathBytes(root string) int64 {
	info, err := os.Lstat(root)
	if err != nil {
		return 0
	}
	if info.Mode()&os.ModeSymlink != 0 {
		return 0
	}
	if !info.IsDir() {
		return info.Size()
	}
	var total int64
	_ = filepath.WalkDir(root, func(p string, d fs.DirEntry, err error) error {
		if err != nil {
			return nil
		}
		if d.Type()&os.ModeSymlink != 0 {
			return nil
		}
		if !d.IsDir() {
			if fi, ferr := d.Info(); ferr == nil {
				total += fi.Size()
			}
		}
		return nil
	})
	return total
}

func formatBytes(n int64) string {
	if n <= 0 {
		return "0 B"
	}
	const unit = 1024
	if n < unit {
		return fmt.Sprintf("%d B", n)
	}
	div, exp := int64(unit), 0
	for v := n / unit; v >= unit && exp < 4; v /= unit {
		div *= unit
		exp++
	}
	units := []string{"KB", "MB", "GB", "TB", "PB"}
	return fmt.Sprintf("%.1f %s", float64(n)/float64(div), units[exp])
}

// CleanDownloads cleans uv Python/tool temporary installation leftovers (.temp / .tmp*)
// and clears the uv package/archive cache without removing installed Pythons or tools.
func (c *Client) CleanDownloads(ctx context.Context, emit func(string)) error {
	logLine := func(format string, args ...any) {
		if emit != nil {
			emit(fmt.Sprintf(format, args...))
		}
	}

	if _, verErr, err := c.Run(ctx, "", "--version"); err != nil {
		return fmt.Errorf("未检测到可用 uv 命令: %s", firstNonEmpty(strings.TrimSpace(verErr), err.Error()))
	}

	var (
		totalRemoved int
		totalFreed   int64
		allWarnings  []string
	)

	cleanInstallDir := func(label, dir string) {
		dir = strings.TrimSpace(dir)
		if dir == "" {
			return
		}
		tempDir := filepath.Join(dir, ".temp")
		if st, err := os.Lstat(tempDir); err == nil && st.IsDir() && st.Mode()&os.ModeSymlink == 0 {
			logLine("正在清理 %s 临时目录：%s", label, tempDir)
			rm, freed, warns := CleanDirContents(tempDir)
			totalRemoved += rm
			totalFreed += freed
			allWarnings = append(allWarnings, warns...)
			if rm > 0 {
				logLine("已清理 %s .temp 目录：移除 %d 项，释放 %s", label, rm, formatBytes(freed))
			} else {
				logLine("%s .temp 目录无残留文件", label)
			}
		}

		rmTmp, freedTmp, tmpWarns := CleanTempEntries(dir)
		totalRemoved += rmTmp
		totalFreed += freedTmp
		allWarnings = append(allWarnings, tmpWarns...)
		if rmTmp > 0 {
			logLine("已清理 %s 临时残留：移除 %d 项，释放 %s", label, rmTmp, formatBytes(freedTmp))
		}
	}

	if pyDir, _, err := c.Run(ctx, "", "python", "dir"); err == nil {
		cleanInstallDir("Python 安装", pyDir)
	}
	if toolDir, _, err := c.Run(ctx, "", "tool", "dir"); err == nil {
		cleanInstallDir("全局工具", toolDir)
	}

	cacheDir := ""
	if out, _, err := c.Run(ctx, "", "cache", "dir"); err == nil {
		cacheDir = strings.TrimSpace(out)
	}
	cacheSize := ""
	if out, _, err := c.Run(ctx, "", "cache", "size", "--human", "--preview-features", "cache-size"); err == nil {
		cacheSize = strings.TrimSpace(out)
	}

	if cacheDir != "" && cacheSize != "" {
		logLine("正在清理 uv 缓存 (%s，当前占用 %s)：$ uv cache clean", cacheDir, cacheSize)
	} else if cacheDir != "" {
		logLine("正在清理 uv 缓存 (%s)：$ uv cache clean", cacheDir)
	} else {
		logLine("正在执行：$ uv cache clean")
	}

	if err := c.RunStreaming(ctx, "", emit, "cache", "clean"); err != nil {
		return fmt.Errorf("执行 uv cache clean 失败: %w", err)
	}

	for _, w := range allWarnings {
		logLine("[提示] %s", w)
	}
	if totalRemoved > 0 {
		logLine("清理汇总：已清空 uv 缓存，并额外移除安装残留 %d 项（释放 %s）；已安装 Python 与全局工具未受影响", totalRemoved, formatBytes(totalFreed))
	} else {
		logLine("清理汇总：已清空 uv 缓存，未发现额外安装临时残留（已安装 Python 与全局工具未受影响）")
	}
	return nil
}
