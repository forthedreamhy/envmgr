<p align="center">
  <img src="assets/icon.svg" width="84" height="84" alt="envmgr icon" />
</p>

<h1 align="center">envmgr</h1>

<p align="center">
  <strong>A lightweight desktop GUI for <a href="https://mise.jdx.dev/">mise</a> and <a href="https://docs.astral.sh/uv/">uv</a>, built with Rust &amp; WebView2 (<a href="https://github.com/tauri-apps/wry">wry</a> / <a href="https://github.com/tauri-apps/tao">tao</a>).</strong>
</p>

<p align="center">
  <a href="#中文">中文</a> · <a href="#english">English</a>
</p>

---

## 中文

`envmgr` 是一款使用 **Rust + `tao`/`wry`（Windows 原生 WebView2）+ `axum`** 构建的桌面环境与版本管理工具，统一集成 [mise](https://mise.jdx.dev/) 与 [uv](https://docs.astral.sh/uv/)，开箱即用、单文件部署（原 Go + Wails 版本已备份在 `backup/go` 分支）。

### 主要功能

#### mise 运行时管理
- **概览与全局默认版本**：查看本机 `mise` 版本、配置/数据/Shims 目录及所有全局默认工具版本，支持一键切换、添加（支持工具收藏置顶与输入框一键清空）或移除全局配置。
- **文件夹版本与一键切版本**：
  - 调用系统原生「选择文件夹」对话框或手动输入路径，自动记忆最近打开与置顶的项目目录。
  - 清晰区分「目录配置」与「继承全局」版本，自动检测未信任目录并提供一键 `mise trust`。
  - 支持一键切换目录版本（可选自动匹配、`mise.toml`、`mise.local.toml` 或 `.tool-versions`）、一键安装目录缺失版本，并支持本目录配置文件内容实时预览。
- **已安装版本管理**：按工具分组展示全部已安装版本与状态标签（全局默认 / 当前目录生效 / 可清理），支持一键设为全局、应用到当前目录、卸载，以及带两步高危确认（需输入 `clean all`）的 `mise prune` 清理。
- **可安装版本浏览**：检索 `mise registry` 官方工具目录（支持点击星标收藏置顶，以及 `aqua:` / `github:` 等自定义 backend），倒序展示远程可安装版本与发布日期，支持一键安装、设为全局或直接应用到当前目录。

#### uv Python 生态集成
- **Python 版本管理**：卡片化展示本机已安装 Python 解释器，支持全局默认（`uv python pin --global`）与项目目录 `.python-version` 一键切换、创建 `.venv` 虚拟环境，并支持按 `CPython` / `PyPy` / `GraalPy`、预发布版与自由线程等条件筛选安装远程 Python。
- **uv 全局工具**：查看、安装、单个/全部升级与卸载 `uv tool` 隔离环境中的全局 Python CLI 工具，并附带常用工具快捷安装。
- **缓存管理**：实时查看 `uv` 缓存占用，支持清理悬空缓存（`uv cache prune`）与带两步 `clean all` 确认的清空全部缓存（`uv cache clean`）。

#### 桌面体验
- **文件夹双向联动**：在「文件夹版本」页同时查看并切换该目录的 `mise` 工具与 `uv Python`（`.python-version` / `.venv`），刷新时同步更新已安装版本列表。
- **独立显式刷新与清理**：左侧栏 `MISE` 与 `UV` 分组标题旁提供一键刷新与安装包/安装残留清理按钮，支持同步状态并安全清理下载目录、临时残留与本地缓存（不影响已安装版本）。
- **便携单文件配置**：首次启动在可执行文件同目录自动生成 `envmgr-config.json`，集中保存收藏工具、快捷文件夹与上次打开目录（并在「全局概览 → 环境路径」中提供一键打开与复制）。
- **实时任务日志抽屉**：所有安装、切换、卸载等操作在后台异步执行并实时流式输出命令日志，完成后自动刷新界面状态。
- **深浅色主题**：内置深色/浅色主题切换并自动本地持久化记忆。

### 环境要求

- Rust 1.88+（2024 Edition）
- 已安装 [mise](https://mise.jdx.dev/) 和/或 [uv](https://docs.astral.sh/uv/)
- Windows 10/11（系统自带 Microsoft Edge WebView2 Runtime）；Linux 桌面窗口需安装 `libgtk-3-dev`、`libwebkit2gtk-4.1-dev` 并启用 `--features linux-desktop`（无图形环境可直接使用 `--web` 模式）

### 编译与运行

```powershell
# 1. 直接运行桌面窗口
cargo run

# 2. 编译为独立无控制台窗口的可执行文件（产物位于 target\release\envmgr.exe）
cargo build --release

# 3. 可选：以本机 Web 模式启动（仅监听回环地址）
.\target\release\envmgr.exe --web 127.0.0.1:8787

# 4. 运行单元测试与接口测试
cargo test
```

> [!WARNING]
> **Web 模式安全说明**
>
> - Web 模式仅推荐用于本机开发与调试。请显式指定 `127.0.0.1`，并在浏览器中打开 `http://127.0.0.1:8787`。
> - 不带主机地址的 `--web :8787` 会监听所有可用网络接口，而不是仅监听本机；打印本机访问地址不代表服务只允许本机连接。其他设备是否能访问取决于防火墙及网络配置。
> - Web 服务使用 HTTP，且具备安装、卸载、切换运行时版本、修改项目配置和清理缓存等本地管理能力。若其他设备能够访问服务，可能造成环境配置被意外修改或数据丢失。请勿直接暴露到公网或不受信任的局域网，也不要通过端口转发对外开放。
> - 如确需远程访问，请自行设置严格的访问权限、身份认证、HTTPS 和防火墙规则。普通桌面模式通过 WebView 自定义协议直接路由请求，不启动独立网络监听端口，日常使用推荐桌面模式。

---

## English

`envmgr` is a lightweight desktop GUI for managing [mise](https://mise.jdx.dev/) runtimes and the [uv](https://docs.astral.sh/uv/) Python ecosystem. Built with **Rust + `tao`/`wry` (native WebView2 on Windows) + `axum`**, it compiles into a single standalone executable with embedded frontend assets (the previous Go + Wails implementation is preserved on the `backup/go` branch).

### Features

#### mise Runtime Management
- **Overview & Global Defaults**: Inspect local `mise` version, environment directories (`config` / `data` / `shims` / `cache`), and all global default tool versions. Switch, add (with pinnable favorite tools and quick-clear inputs), or remove global defaults in one click.
- **Folder / Project Version Switching**:
  - Pick any project directory via the native OS folder dialog or paste a path, with persistent recent & pinned folder history.
  - Clearly distinguishes local project overrides from inherited global versions, automatically detects untrusted configs with one-click `mise trust`, and previews local `mise.toml` / `.tool-versions` contents.
  - One-click version switching into `auto`, `mise.toml`, `mise.local.toml`, or `.tool-versions`, plus one-click installation of all missing tools in the folder.
- **Installed Versions**: Grouped view of all installed tool versions with status badges (Global / Active in Folder / Prunable), one-click set global, apply to current folder, uninstall, and `mise prune` protected by a two-step confirmation dialog (requiring `clean all`).
- **Available Versions & Registry Browser**: Search the full `mise registry` catalog (with star-to-favorite sorting and custom backend specifiers like `aqua:` / `github:`), browse newest-first remote releases with release dates, and install, set global, or apply directly to the active folder.

#### uv Python Ecosystem
- **Python Version Management**: Card grid of installed uv Python interpreters, one-click global (`uv python pin --global`) and folder (`.python-version`) version switching, `.venv` creation, and a filterable catalog of downloadable `CPython`, `PyPy`, and `GraalPy` builds (including `--all-versions`, prereleases, and free-threaded variants).
- **uv Global Tools**: Install, upgrade (single or `--all`), and uninstall isolated Python CLI tools via `uv tool`, with curated starter tools ready for one-click installation.
- **Cache Management**: View `uv` cache usage, prune dangling entries (`uv cache prune`), or wipe the entire cache (`uv cache clean`) guarded by the same two-step `clean all` confirmation.

#### Desktop Experience
- **Unified Project Folder View**: Selecting a folder loads and manages both `mise` tools and `uv` Python (`.python-version` / `.venv`) side by side, with folder refresh staying in sync with installed versions.
- **Explicit Per-Engine Refresh & Cleanup**: Dedicated refresh and download/leftover cleanup buttons on the `MISE` and `UV` sidebar group headers make it easy to resync state and safely clear downloaded archives, temporary install leftovers, and caches without touching installed versions.
- **Portable Config File**: Automatically creates `envmgr-config.json` next to the executable on first launch to store favorite tools, recent/pinned folders, and the last opened directory (with quick copy and open-folder actions in Overview).
- **Live Task Log Drawer**: All mutating commands run asynchronously in the background with real-time log streaming and automatic UI refresh upon completion.
- **Dark & Light Themes**: Built-in dark/light theme switcher persisted locally.

### Prerequisites

- Rust 1.88+ (2024 Edition)
- [mise](https://mise.jdx.dev/) and/or [uv](https://docs.astral.sh/uv/) installed locally
- Windows 10/11 with Microsoft Edge WebView2 Runtime (Linux native desktop requires `libgtk-3-dev` + `libwebkit2gtk-4.1-dev` and `--features linux-desktop`; `--web` mode works without GUI libs)

### Build & Run

```powershell
# 1. Run desktop window directly
cargo run

# 2. Build standalone GUI executable (no console window, output: target\release\envmgr.exe)
cargo build --release

# 3. Optional: launch in local web server mode (loopback only)
.\target\release\envmgr.exe --web 127.0.0.1:8787

# 4. Run unit & API tests
cargo test
```

> [!WARNING]
> **Web Mode Security**
>
> - Web mode is recommended only for local development and debugging. Explicitly bind to `127.0.0.1` and open `http://127.0.0.1:8787` in your browser.
> - A hostless address such as `--web :8787` listens on all available network interfaces, not just localhost. Printing a local URL does not restrict access to this machine. Actual reachability depends on firewall and network configuration.
> - The Web service uses HTTP and provides local management operations such as installing, uninstalling and switching runtime versions, modifying project configuration, and clearing caches. Access from other devices may lead to unintended configuration changes or data loss. Do not expose it directly to the public internet or untrusted local networks, including through port forwarding.
> - If remote access is necessary, configure strict access controls, authentication, HTTPS, and firewall rules yourself. The normal desktop mode routes requests internally over a custom WebView protocol without opening a network port and is recommended for daily use.
