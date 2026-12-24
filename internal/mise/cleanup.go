package mise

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

// CleanTempEntries removes explicit temporary or incomplete installation leftovers inside dir
// up to maxDepth subdirectories deep (0 = direct children of dir, 1 = children of tool subdirs).
func CleanTempEntries(dir string, maxDepth int) (removed int, freed int64, warnings []string) {
	cleanDir := filepath.Clean(strings.TrimSpace(dir))
	if cleanDir == "" || cleanDir == "." {
		return 0, 0, nil
	}
	st, err := os.Lstat(cleanDir)
	if err != nil || !st.IsDir() || st.Mode()&os.ModeSymlink != 0 {
		return 0, 0, nil
	}

	var scan func(cur string, depth int)
	scan = func(cur string, depth int) {
		entries, err := os.ReadDir(cur)
		if err != nil {
			warnings = append(warnings, fmt.Sprintf("扫描目录 %s 失败: %v", cur, err))
			return
		}
		for _, entry := range entries {
			name := entry.Name()
			target := filepath.Join(cur, name)
			info, lerr := os.Lstat(target)
			if lerr != nil {
				continue
			}
			if isTempLeftoverName(name) {
				size := measurePathBytes(target)
				if err := os.RemoveAll(target); err != nil {
					warnings = append(warnings, fmt.Sprintf("跳过无法删除的临时残留 %s: %v", target, err))
					continue
				}
				removed++
				freed += size
				continue
			}
			if depth < maxDepth && info.IsDir() && info.Mode()&os.ModeSymlink == 0 && !strings.HasPrefix(name, ".") {
				scan(target, depth+1)
			}
		}
	}

	scan(cleanDir, 0)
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

// CleanDownloads removes downloaded archives, temporary install leftovers, and clears mise cache
// without deleting any installed tool versions or configuration files.
func (c *Client) CleanDownloads(ctx context.Context, emit func(string)) error {
	logLine := func(format string, args ...any) {
		if emit != nil {
			emit(fmt.Sprintf(format, args...))
		}
	}

	doc, err := c.Doctor(ctx, true)
	if err != nil {
		return err
	}

	var (
		totalRemoved int
		totalFreed   int64
		allWarnings  []string
	)

	if dataDir := strings.TrimSpace(doc.Dirs["data"]); dataDir != "" {
		downloadsDir := filepath.Join(dataDir, "downloads")
		logLine("正在清理下载目录：%s", downloadsDir)
		rm, freed, warns := CleanDirContents(downloadsDir)
		totalRemoved += rm
		totalFreed += freed
		allWarnings = append(allWarnings, warns...)
		if rm > 0 {
			logLine("已清理 downloads 目录：移除 %d 项，释放 %s", rm, formatBytes(freed))
		} else {
			logLine("downloads 目录无残留文件")
		}

		installsDir := filepath.Join(dataDir, "installs")
		logLine("正在检查安装目录临时残留：%s", installsDir)
		rmTmp, freedTmp, tmpWarns := CleanTempEntries(installsDir, 1)
		totalRemoved += rmTmp
		totalFreed += freedTmp
		allWarnings = append(allWarnings, tmpWarns...)
		if rmTmp > 0 {
			logLine("已清理安装临时残留：移除 %d 项，释放 %s", rmTmp, formatBytes(freedTmp))
		} else {
			logLine("未发现安装临时残留")
		}
	}

	cacheDir := strings.TrimSpace(doc.Dirs["cache"])
	var cacheBefore int64
	if cacheDir != "" {
		cacheBefore = measurePathBytes(cacheDir)
		logLine("正在清理缓存目录 (%s，当前约 %s)：$ mise cache clear", cacheDir, formatBytes(cacheBefore))
	} else {
		logLine("正在执行：$ mise cache clear")
	}

	if err := c.RunStreaming(ctx, "", emit, "cache", "clear"); err != nil {
		return fmt.Errorf("执行 mise cache clear 失败: %w", err)
	}

	if cacheDir != "" {
		cacheAfter := measurePathBytes(cacheDir)
		if cacheBefore > cacheAfter {
			freedCache := cacheBefore - cacheAfter
			totalFreed += freedCache
			logLine("已清理 mise 缓存：释放 %s", formatBytes(freedCache))
		}
	}

	for _, w := range allWarnings {
		logLine("[提示] %s", w)
	}
	logLine("清理汇总：移除残留项 %d 个，累计释放约 %s（已安装工具与配置均未受影响）", totalRemoved, formatBytes(totalFreed))
	return nil
}
