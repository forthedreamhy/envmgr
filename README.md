# envmgr

使用 Go + Wails v2（Windows 原生 WebView2，无需 CGO）构建的 [mise](https://mise.jdx.dev/) 与 [uv](https://docs.astral.sh/uv/) 桌面环境与版本管理器。

## 主要功能

### mise 运行时管理
- **概览与全局默认版本**：查看本机 `mise` 版本、配置与数据目录、所有当前全局默认版本，支持一键切换、添加（带工具收藏置顶与清空按钮）或移除全局配置。
- **文件夹版本与一键切版本**：
  - 调用系统原生「选择文件夹」对话框或手动输入路径，自动持久化最近打开与置顶的项目目录。
  - 清晰区分「目录配置」与「继承全局」版本，自动检测未信任目录并提供一键 `mise trust`。
  - 支持一键切换目录版本（可选写入 `mise.toml`、`mise.local.toml` 或 `.tool-versions`）、一键安装目录缺失版本与配置文件内容预览。
- **已安装版本管理**：按工具分组展示已安装版本与状态标签（全局默认 / 当前目录生效 / 可清理），支持一键设为全局、应用到当前目录、卸载与带两步安全确认（需输入 `clean all`）的 `mise prune` 清理。
- **可安装版本浏览**：检索 `mise registry` 全部官方工具（支持收藏置顶与自定义 backend 如 `aqua:` / `github:`），按最新倒序展示远程版本与发布日期，一键安装、设为全局或应用到当前目录。

### uv Python 生态集成
- **Python 版本管理**：卡片化展示本机已安装 Python 解释器，支持全局 `uv python pin --global` 与目录 `.python-version` 一键切换、创建项目 `.venv` 虚拟环境，并按 `CPython` / `PyPy` / `GraalPy` 与版本条件筛选安装远程 Python。
- **uv 全局工具**：查看、安装、单个/全部升级与卸载 `uv tool` 隔离环境的 Python CLI 工具，内置精选常用工具快捷安装。
- **缓存管理**：实时查看 `uv` 缓存占用，支持悬空缓存清理（`uv cache prune`）与带两步确认的清空全部缓存（`uv cache clean`）。

### 通用体验
- **实时任务日志抽屉**：所有耗时命令后台异步运行并实时流式输出日志，完成后自动刷新页面状态。
- **深浅色主题**：支持深色与浅色主题一键切换并本地记忆。

## 编译与运行

### 1. 直接运行桌面窗口

```powershell
go run -tags desktop,production .
```

### 2. 编译为独立无控制台窗口 `.exe`

```powershell
go build -tags desktop,production -ldflags "-s -w -H windowsgui" -o envmgr.exe .
```

### 3. 可选：本地 Web 模式启动

```powershell
.\envmgr.exe --web :8787
```

## 运行测试

```powershell
go test ./...
```
