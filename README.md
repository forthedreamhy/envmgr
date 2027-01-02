<p align="center">
  <img src="assets/icon.svg" width="84" height="84" alt="EnvMgr icon" />
</p>

<h1 align="center">EnvMgr</h1>

<p align="center">
  <strong>A lightweight desktop manager for <a href="https://mise.jdx.dev/">mise</a> and <a href="https://docs.astral.sh/uv/">uv</a> — manage global &amp; per-project runtimes, Python versions, tools, and caches in one portable executable.</strong>
</p>

<p align="center">
  <a href="#中文">中文</a> ·
  <a href="#english">English</a> ·
  <a href="https://github.com/forthedreamhy/envmgr/releases">Releases</a>
</p>

---

## 中文

### 项目简介

**EnvMgr** 是一款轻量级、单文件免安装的桌面环境与版本管理工具，将 [mise](https://mise.jdx.dev/)（Node.js、Go、Java、Rust 等多语言运行时与 CLI 工具管理）与 [uv](https://docs.astral.sh/uv/)（Python 解释器、虚拟环境与全局工具管理）统一整合在一个界面中。

无需反复记忆和敲写命令行参数，通过可视化界面即可完成全局默认版本切换、按项目目录隔离版本、检测过时工具一键升级、安装远程版本以及安全清理缓存与安装残留。

### 主要功能

#### 1. mise 运行时与工具管理
- **全局概览与一键升级**：查看本机 `mise` 版本、配置/数据/Shims/缓存目录及全局默认工具版本；自动检测过时版本并提供一键「升级」，支持收藏常用工具置顶、快速切换、添加或移除全局配置。
- **文件夹（项目级）版本管理**：
  - 支持原生系统对话框选择目录或直接输入路径，自动记忆最近打开与置顶的项目目录。
  - 清晰区分「目录本地配置」与「继承全局」版本，自动检测未信任目录并提供一键 `mise trust`。
  - 支持将版本写入自动匹配目标、`mise.toml`、`mise.local.toml` 或 `.tool-versions`，一键安装目录缺失版本，支持实时预览并一键打开本地配置文件。
- **已安装版本管理**：按工具分组查看全部已安装版本与状态标签（全局默认 / 当前目录生效 / 可清理），支持一键设为全局、应用到当前目录、单独卸载，以及带两步 `clean all` 确认的 `mise prune` 清理。
- **可安装版本浏览**：检索完整 `mise registry` 目录（支持星标收藏置顶以及 `aqua:` / `github:` 等自定义 backend），按发布时间倒序展示远程版本，支持一键安装、设为全局或直接应用到当前目录。

#### 2. uv Python 生态管理
- **Python 版本与虚拟环境**：卡片化展示本机已安装的 Python 解释器，支持一键切换全局默认（`uv python pin --global`）与项目目录 `.python-version`、一键创建 `.venv` 虚拟环境；支持按 `CPython` / `PyPy` / `GraalPy`、预发布版与自由线程等条件筛选安装远程 Python。
- **uv 全局工具**：查看、安装、单个或全部升级、卸载 `uv tool` 隔离环境中的全局 Python CLI 工具，附带常用工具快捷安装。
- **缓存管理**：实时查看 `uv` 缓存占用，支持清理悬空缓存（`uv cache prune`）以及带两步 `clean all` 确认的清空全部缓存（`uv cache clean`）。

#### 3. 桌面体验与可靠性
- **同目录双引擎联动**：在「文件夹版本」页同时查看并切换当前项目的 `mise` 工具与 `uv` Python（`.python-version` / `.venv`），配置修改后自动同步刷新状态。
- **任务队列、实时日志与随时取消**：所有安装、切换、卸载等操作在后台异步执行，同引擎任务自动排队防写冲突、跨引擎保持并行；底部任务抽屉实时流式输出日志，支持随时「取消」排队或运行中的任务。
- **侧边栏显式刷新与残留清理**：`MISE` 与 `UV` 分组标题旁提供一键刷新与下载残留清理按钮，可安全清理安装包、临时残留与缓存（不影响已安装版本）。
- **便携配置与窗口记忆**：首次启动在可执行文件同目录自动生成 `envmgr-config.json`（原子写入防损坏），集中保存收藏工具、快捷目录、上次打开目录以及窗口大小/最大化状态；支持在「环境路径」中一键打开或复制配置文件。
- **单实例与深浅色主题**：Windows 重复启动自动唤醒已有窗口避免多开冲突；内置深色/浅色主题自动持久化记忆。

---

### 如何使用

#### 1. 环境准备
- 操作系统：**Windows 10 / 11**（系统自带 Microsoft Edge WebView2，无需安装额外运行库）。
- 已安装 [mise](https://mise.jdx.dev/) 和/或 [uv](https://docs.astral.sh/uv/)（只需安装你用到的引擎，缺省其中一个不影响另一个正常使用）。

#### 2. 下载与启动（推荐）
1. 打开 [GitHub Releases](https://github.com/forthedreamhy/envmgr/releases)，下载最新版本的 `envmgr-v*-windows-amd64.exe`。
2. 将可执行文件放在任意固定目录（例如 `D:\Tools\envmgr\`），直接**双击运行**即可打开桌面窗口。
3. 首次启动会自动在同目录生成 `envmgr-config.json` 用于保存收藏工具、常用目录与窗口设置，拷贝整个目录即可实现便携迁移。

#### 3. 日常使用指南
- **查看与升级全局版本**：进入「全局概览」，即可查看当前全局生效的所有工具版本、快速切换或添加新工具；如果检测到可用更新，行内会显示新版本提示，点击「升级」即可一键更新。
- **为指定项目切换版本**：
  1. 点击左侧栏快捷目录旁的 **选择文件夹**（或在「文件夹版本」页选择/输入项目路径）。
  2. 若项目目录尚未被 `mise` 信任，点击顶部提示的 **信任目录**（`mise trust`）。
  3. 在页面中即可同时为该目录指定或切换 `mise` 工具版本（写入 `mise.toml` / `mise.local.toml` / `.tool-versions`）与 `uv` Python 版本（写入 `.python-version` / 创建 `.venv`）；若项目有未安装的版本，点击 **安装缺失版本** 一键补齐。
  4. 右侧/底部可实时预览目录配置文件，点击 **打开文件** 可直接用默认编辑器打开。
- **安装新工具或 Python**：
  - 安装 `mise` 工具：切换到「可安装版本」，搜索工具名（可点星标收藏），选择所需版本点击「安装」、「设为全局」或「应用到目录」。
  - 安装 Python：切换到「Python 可安装」，按类型/筛选条件找到版本后点击安装，或直接安装并设为全局默认 / 应用到当前目录。
- **查看日志与取消任务**：触发任意安装、切换或清理后，页面底部「任务日志」抽屉会实时显示命令输出与执行状态；如发现选错版本或网络卡顿，可直接点击任务右侧的 **取消** 按钮中止。
- **安全清理空间**：
  - 清理安装包与临时残留：点击左侧栏 `MISE` 或 `UV` 标题旁的扫帚图标，不会删除已安装的运行时或工具。
  - 清理未使用版本或全部缓存：使用「清理未使用版本（`mise prune`）」或「清空全部缓存（`uv cache clean`）」，需按提示两步确认并输入 `clean all` 后才会执行。

#### 4. 命令行选项（可选）

```powershell
# 启动桌面窗口（默认）
.\envmgr.exe

# 以本机 Web 服务模式启动（不弹出桌面窗口，适合调试或无桌面环境）
.\envmgr.exe --web 127.0.0.1:8787

# 查看版本号 / 帮助
.\envmgr.exe --version
.\envmgr.exe --help
```

> [!WARNING]
> **Web 模式安全说明**
> - Web 模式仅推荐用于本机开发与调试，请显式绑定 `127.0.0.1` 并在本机浏览器访问 `http://127.0.0.1:8787`。
> - 不带主机地址的 `--web :8787` 会监听所有网络接口；尽管 `--web` 模式内置了跨站请求（CSRF）校验，但服务本身使用 HTTP 且不含身份认证，具备本地环境修改与缓存清理能力，**切勿暴露到公网或不受信任的局域网**。
> - 日常使用请直接双击运行桌面模式，桌面模式通过 WebView 自定义协议内部通信，不监听任何网络端口。

#### 5. 从源码编译（开发者）

前置要求：Rust 1.88+（2024 Edition）；Linux 原生桌面窗口另需安装 `libgtk-3-dev`、`libwebkit2gtk-4.1-dev` 并启用 `--features linux-desktop`（无图形环境可直接编译并使用 `--web` 模式）。

```powershell
# 开发运行
cargo run

# 编译发布版单文件（产物位于 target\release\envmgr.exe）
cargo build --release --locked

# 运行测试与代码检查
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

*(原 Go + Wails 实现保留在 `backup/go` 分支。)*

---

## English

### Overview

**EnvMgr** is a lightweight, single-binary desktop environment and version manager that unifies [mise](https://mise.jdx.dev/) (multi-language runtimes & CLI tools such as Node.js, Go, Java, Rust) and [uv](https://docs.astral.sh/uv/) (Python interpreters, `.venv` virtual environments, and isolated Python CLI tools) into one clean interface.

Instead of memorizing subcommands and editing config files by hand, you can inspect and switch global defaults, isolate versions per project folder, upgrade outdated tools in one click, install remote releases, and safely clean caches or temporary install leftovers.

### Features

#### 1. mise Runtime & Tool Management
- **Overview & One-Click Upgrade**: Inspect local `mise` version, environment directories (`config` / `data` / `shims` / `cache`), and all global defaults. Automatically detects outdated global tools with a one-click **Upgrade** action, plus star-to-pin favorite tools and quick switching, adding, or removing.
- **Folder / Project Version Management**:
  - Pick any project directory via the native OS folder dialog or paste a path, with persistent recent & pinned folders.
  - Clearly distinguishes local project overrides from inherited global versions, detects untrusted configs with one-click `mise trust`, and lets you install all missing project versions at once.
  - Switch versions into `auto`, `mise.toml`, `mise.local.toml`, or `.tool-versions`, with live preview and one-click opening of local config files in your default editor.
- **Installed Versions**: Grouped view of all installed tool versions with status badges (Global / Active in Folder / Prunable), quick actions to set global, apply to current folder, or uninstall, plus `mise prune` guarded by a two-step `clean all` confirmation.
- **Available Versions & Registry Browser**: Search the full `mise registry` catalog (with favorite pinning and custom backends like `aqua:` / `github:`), view newest-first remote releases with release dates, and install or apply them directly.

#### 2. uv Python Ecosystem
- **Python Versions & Virtual Environments**: Card grid of installed Python interpreters with one-click global pinning (`uv python pin --global`), folder `.python-version` switching, and `.venv` creation. Filter and download remote `CPython`, `PyPy`, and `GraalPy` builds (including prereleases and free-threaded variants).
- **uv Global Tools**: List, install, upgrade (individual or `--all`), and uninstall isolated Python CLI tools via `uv tool`, with quick-install shortcuts for popular tools.
- **Cache Management**: Inspect `uv` cache disk usage, prune dangling entries (`uv cache prune`), or wipe all caches (`uv cache clean`) with two-step `clean all` confirmation.

#### 3. Desktop Experience & Reliability
- **Unified Project Folder View**: Manage both `mise` tools and `uv` Python (`.python-version` / `.venv`) side by side for the active project directory.
- **Task Queue, Live Logs & Cancellation**: Mutating operations run asynchronously in the background—serialized per engine (`mise` / `uv`) to avoid config write conflicts while staying concurrent across engines. Watch real-time streamed command logs in the bottom drawer and **Cancel** queued or running tasks at any time.
- **Explicit Per-Engine Refresh & Leftover Cleanup**: Dedicated refresh and download/leftover cleanup buttons beside the `MISE` and `UV` sidebar headers safely remove downloaded archives, temporary install files, and caches without touching installed runtimes.
- **Portable Config & Window Persistence**: Automatically creates `envmgr-config.json` next to the executable (using atomic file writes) to store favorite tools, recent/pinned folders, last opened directory, and window size/maximized state, with quick copy and open-file actions in Overview.
- **Single-Instance & Themes**: Launching a second instance on Windows automatically focuses the existing window; includes persistent Dark and Light themes.

---

### How to Use

#### 1. Prerequisites
- **Windows 10 / 11** (includes Microsoft Edge WebView2 out of the box—no extra runtime needed).
- Local installation of [mise](https://mise.jdx.dev/) and/or [uv](https://docs.astral.sh/uv/) (you only need whichever tool you use).

#### 2. Download & Run (Recommended)
1. Download the latest `envmgr-v*-windows-amd64.exe` from [GitHub Releases](https://github.com/forthedreamhy/envmgr/releases).
2. Place it in any folder (e.g. `D:\Tools\envmgr\`) and **double-click** to launch.
3. On first launch, `envmgr-config.json` is created alongside the executable to store your favorites, recent folders, and window geometry—making the entire folder portable.

#### 3. Daily Workflows
- **Manage Global Defaults**: Open **Overview** to view, add, switch, or remove global tool versions. When newer releases are available, click **Upgrade** right in the table row.
- **Switch Versions for a Project Folder**:
  1. Click the folder picker in the sidebar (or open **Folder Versions** and choose/enter a project path).
  2. If `mise` reports the directory as untrusted, click **Trust Folder** (`mise trust`).
  3. Set or switch `mise` tools (`mise.toml` / `mise.local.toml` / `.tool-versions`) and `uv` Python (`.python-version` / `.venv`) in the same view, install any missing versions in one click, and preview or open the local config file directly.
- **Install New Tools or Python**:
  - Use **Available Versions** to search `mise` tools and install, set global, or apply directly to the active folder.
  - Use **uv → Available Python** to filter and install Python builds globally or straight into the active project.
- **Monitor & Cancel Tasks**: All operations stream live logs to the bottom **Task Logs** drawer; click **Cancel** on any queued or running task to stop it immediately.
- **Clean Up Disk Space**:
  - Click the broom icon next to `MISE` or `UV` in the sidebar to safely clear download archives and temporary install leftovers (installed versions stay intact).
  - High-impact cleanups (`mise prune` / `uv cache clean`) require typing `clean all` in a two-step confirmation dialog.

#### 4. CLI Options (Optional)

```powershell
# Launch the desktop window (default)
.\envmgr.exe

# Start in local web server mode (no desktop window; useful for debugging or headless environments)
.\envmgr.exe --web 127.0.0.1:8787

# Show version or usage help
.\envmgr.exe --version
.\envmgr.exe --help
```

> [!WARNING]
> **Web Mode Security**
> - Web mode is intended for local development and debugging only. Explicitly bind to `127.0.0.1` and open `http://127.0.0.1:8787`.
> - A hostless address like `--web :8787` binds to all network interfaces. Although `--web` mode enforces browser CSRF checks, it serves plain HTTP with no authentication while exposing local runtime/config management—**do not expose it to the public internet or untrusted LANs**.
> - For everyday use, launch the normal desktop window, which communicates internally over a custom WebView protocol without opening any network port.

#### 5. Building from Source (Developers)

Requires Rust 1.88+ (2024 Edition). Native desktop windows on Linux additionally require `libgtk-3-dev`, `libwebkit2gtk-4.1-dev`, and `--features linux-desktop` (`--web` mode builds without GUI libraries).

```powershell
# Run in development mode
cargo run

# Build standalone release binary (output: target\release\envmgr.exe)
cargo build --release --locked

# Run tests and lint checks
cargo test --locked
cargo clippy --locked --all-targets -- -D warnings
```

*(The legacy Go + Wails implementation is preserved on the `backup/go` branch.)*
