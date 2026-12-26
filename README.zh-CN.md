<p align="center">
  <img src="assets/logo.png" width="112" alt="Portus 图标">
</p>

<h1 align="center">Portus</h1>

<p align="center">
  <strong>使用 Rust 和 GPUI 构建的原生、GPU 加速终端、SSH 和 SFTP 客户端。</strong><br>
  支持 macOS（Apple Silicon 与 Intel）、Windows 和 Linux —— 轻量替代 Electron 终端，内置 MCP 服务、Herdr Agent 工作流、Docker 运维与端到端加密云同步。
</p>

<p align="center">
  <a href="https://portus.fastvibe.dev/zh">官方网站</a> ·
  <a href="https://github.com/tyuan511/Portus/releases">下载安装</a> ·
  <a href="LICENSE">MIT 协议</a> ·
  <a href="README.md">English</a> ·
  <strong>简体中文</strong>
</p>

## 产品截图

截图来自 [Portus 交互原型](prototype/index.html)，使用示例数据。

![Portus 原型中的 SSH 终端和 SFTP 文件抽屉](assets/screenshots/ssh-terminal.png)

![按分组展示主机的 Portus 工作台](assets/screenshots/hosts.png)

## 功能特性

### GPU 加速终端与工作区
- **原生 GPUI 渲染**：基于 Rust 与 GPUI 构建，低内存占用、渲染流畅；支持 macOS Liquid Glass 视觉风格、可调窗口不透明度与高斯模糊、**20 套内置主题**（10 套深色 / 10 套浅色）、中英文双语界面、字体连字与回退、中文输入法（IME）、完整 SGR 样式以及 **Kitty / Sixel 内联图形**。
- **现代终端协议**：完整支持 **Kitty 键盘协议**（全部 5 个标志位），内置 `zsh` / `bash` / `fish` 自动 **Shell 集成**（`OSC 7` / `OSC 133`），支持提示符跳转（`⌘↑` / `⌘↓`）、一键复制上一条命令输出（`⇧⌘O`）、长耗时命令后台提醒以及可配置的 `OSC 52` 剪贴板限额。
- **分屏、标签与效率工具**：支持多窗口、可拖拽调整比例的递归分屏（支持放大、均分、方向键切换焦点）、**同步广播输入**（`⌥⇧⌘I`）、恢复已关闭标签（`⇧⌘T`）、标签重命名与固定保护、**Quake 下拉终端**（支持 macOS 全局快捷键）、**工作区预设**、**正则输出触发器**（行高亮、系统通知、提示音）、正则/区分大小写搜索（`⌘F`）、多行粘贴保护、跨软换行链接/路径点击打开与会话日志导出。

### SSH、多协议连接与运维能力
- **多协议与统一命令面板**：内置 SSH（`russh`）、**Mosh**（需本机存在 `mosh`）、**Telnet** 与 **串口（Serial）** 连接；支持导入 `~/.ssh/config`、加密密钥库复用，以及统一 **快速连接** 面板（`⌘K`），聚合临时目标（保留最近记录）、已存主机、已开标签、端口转发与 Herdr Agent。
- **企业级 SSH 网络与安全护栏**：支持多级 **跳板机（`ProxyJump`）**、**SOCKS5 / HTTP / `ProxyCommand`** 代理（兼容跳板首跳及 `~/.ssh/config` 导入）、**SSH 代理转发（`ForwardAgent`）**、**keyboard-interactive（2FA / OTP）** 认证、可配置主机密钥策略（`询问` / `严格` / `自动信任`）、Keepalive 与指数退避自动重连、**生产主机防误操作护栏**，以及重启后的 SSH 会话惰性恢复。
- **端口转发（SSH 隧道）**：支持本地、远程和 SOCKS5 动态转发，并支持从 Docker 容器面板一键创建本地端口转发。
- **实时服务器监控、Docker 与命令片段**：顶部/状态栏实时展示 CPU、内存、磁盘、负载、运行时间与延迟；内置 **Docker 抽屉**，支持实时可搜索容器日志、`Shell` / 启动 / 停止 / 重启操作；**命令片段抽屉**（`⇧⌘S`）可将常用命令一键发送到当前终端。

### 内置 SFTP 文件浏览器
- **侧边文件抽屉（`⇧⌘E`）**：在活跃 SSH 会话旁直接浏览远程目录，支持实时文件名过滤、重命名、`chmod` 权限修改，以及传输队列进度展示与随时取消。
- **拖拽传输与远程编辑**：支持从外部拖入/拖出文件或目录进行递归上传/下载（拖入 SSH 终端可直接上传到当前 `OSC 7` 目录），支持冲突策略（`询问` / `覆盖` / `跳过`），双击远程文件可在本地编辑器打开并在保存后自动回传。

### AI Agent 工作流：内置 MCP、Herdr 与 Git Worktree
- **内置本地 MCP 服务**：按需通过 `stdio`（`Portus --mcp-stdio`）提供 **15 个工具**，桌面端不监听任何网络端口 —— 覆盖 SSH 会话与命令执行、SFTP 目录浏览与读写（写入带 Diff 预览）、命令片段、活跃终端缓冲区与上一条命令输出读取（`OSC 133`）、新建分屏以及会话状态/通知。
- **人工审批与审计护栏**：主机默认 **禁止** 授权，支持按主机细粒度授权、带 TTL 的受控会话、按工具启停、高危规则拦截、密钥自动脱敏、**可编辑命令审批**（修改后自动重算审计哈希）、**活跃会话接管**，以及完整的会话审计与回放。
- **Herdr Agent 集成**：内置原生 NDJSON Socket 客户端与实时事件订阅，提供 **Herdr 抽屉**（`⇧⌘A`）、Agent 状态徽标（`运行中` / `待确认` / `已完成` / `空闲`）、待处理跳转快捷键（`⇧⌘U`），以及通过 SSH 自动发现远程 Herdr 会话。
- **Git Worktree 管理器（`⇧⌘G`）**：支持基于任意分支创建、列表查看与安全清理 Git Worktree，并可直接在新标签中启动 Shell 或 AI 编程 CLI（`claude`、`codex`、`gemini`、`opencode`）。

### 加密保险库、云同步与自动更新
- **加密备份（Vault）**：支持导出与导入基于 AES-256-GCM / Argon2 加密的 `.portus-vault` 备份，覆盖主机、密钥库、端口转发与命令片段（兼容导入旧版 `.bulwark-vault`）。
- **端到端加密云同步**：支持通过 **S3 兼容对象存储** 或 **WebDAV** 跨设备同步配置，提供可选端到端加密、`覆盖` / `合并` 冲突策略与自动同步。
- **内置自动更新**：在 **设置 → 关于** 中支持镜像优先下载与 SHA-256 校验的应用内更新。

## 下载安装

预构建安装包发布在 [GitHub Releases](https://github.com/tyuan511/Portus/releases)：

| 资产 | 平台 |
| --- | --- |
| `Portus-vX.Y.Z-macos-arm64.dmg` | macOS（Apple Silicon） |
| `Portus-vX.Y.Z-macos-x86_64.dmg` | macOS（Intel） |
| `Portus-vX.Y.Z-windows-x86_64.zip` | Windows x64（解压后运行 `Portus.exe`） |
| `Portus-vX.Y.Z-linux-x86_64.tar.gz` | Linux x64（含 `.desktop` 文件与图标） |

> [!NOTE]
> macOS DMG 安装包已使用 Apple Developer ID 证书签名并完成 Apple 公证；Windows 和 Linux 安装包目前未签名。

## 从源码运行

需要 **Rust 1.98** 或更新版本。

```sh
git clone https://github.com/tyuan511/Portus.git
cd Portus
cargo run --locked
```

各平台构建要求：

- **macOS**：需要带 Metal 工具链的 Xcode。如果构建时提示缺少 Metal 工具链，可运行 `xcodebuild -downloadComponent metalToolchain`。参见 [Apple 的 Xcode 组件安装说明](https://developer.apple.com/documentation/Xcode/downloading-and-installing-additional-xcode-components)。
- **Linux**：需要 Wayland 或 X11 会话，以及支持 Vulkan 或 OpenGL 的 GPU 驱动。Debian/Ubuntu 构建依赖：
  ```sh
  sudo apt install libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libudev-dev clang libclang-dev cmake
  ```
- **Windows**：需要 MSVC 工具链（Visual Studio Build Tools）。本地终端默认使用 ConPTY。

## 快速上手与快捷键

在应用中按 `⌘T` 新建本地终端，或按 `⌘K` 打开统一的 **快速连接** 命令面板：可直接输入临时 SSH 目标（如 `user@example.com:22`），也可切换已开标签、开关端口转发或跳转到 Herdr Agent。输入过的临时目标会保存在面板和 `+` 菜单的「最近连接」中。批量导入现有主机可在 **文件 → SSH 主机** 中选择 **导入 SSH Config**。

| 快捷键 | 操作 |
| --- | --- |
| `⌘K` | 打开快速连接与命令面板 |
| `⌘T` / `⇧⌘T` | 新建本地终端 / 恢复已关闭标签 |
| `⌘D` / `⇧⌘D` | 垂直分屏 / 水平分屏 |
| `⇧⌘↩` | 放大 / 还原当前分屏 |
| `⌘F` / `⇧⌘O` | 终端内搜索 / 复制上一条命令输出 |
| `⌘↑` / `⌘↓` | 跳转到上一条 / 下一条 Shell 提示符 |
| `⇧⌘E` / `⇧⌘S` / `⇧⌘A` | 切换 SFTP / 命令片段 / Herdr 抽屉 |
| `⇧⌘G` | 新建 Git Worktree 标签 |
| `⇧⌘U` | 跳转到下一个待处理的 Agent |
| `⌥⇧⌘I` | 开关跨分屏同步广播输入 |
| `⌘,` | 打开设置 |

> [!TIP]
> 核心快捷键可在 **设置 → 快捷键** 中自定义，Quake 下拉终端的系统全局快捷键可在 **设置 → 终端与 Shell** 中配置。

## MCP 接入（AI Agent）

Portus 的 **Model Context Protocol（MCP）** 服务仅通过 `stdio` 传输：AI 客户端按需拉起 `Portus --mcp-stdio`，随客户端关闭而退出，桌面应用不监听任何网络端口。

在 **设置 → MCP 服务** 中选择客户端预设（**Claude Code**、**Codex**、**Antigravity**、**Cursor**、**OpenCode** 或 **Pi**），点击 **复制配置** 即可接入。使用源码构建时，将配置中的启动命令改为编译产物 `Portus` 的绝对路径。

| 类别 | MCP 工具 |
| --- | --- |
| **SSH 与命令执行** | `list_hosts`、`open_host_session`、`execute_command`、`close_host_session` |
| **SFTP 文件操作** | `sftp_list`、`sftp_read`、`sftp_write` |
| **命令片段** | `list_snippets`、`run_snippet` |
| **终端与 Agent** | `list_terminal_sessions`、`read_terminal_buffer`、`get_last_command_output`、`open_split_pane`、`set_session_status`、`notify_session` |

> [!IMPORTANT]
> 所有主机默认授权为 **禁止**。可在 **设置 → MCP 服务 → 主机授权与策略** 中配置按主机授权与高危规则。保持 Portus 运行即可在 **实时会话与审批** 中审阅、编辑、批准或接管待审批请求；Portus 未运行时，需要审批的请求会被自动拒绝，其余已允许的工具不受影响。

## 设置、加密备份与云同步

macOS 上的配置文件保存在 `~/Library/Application Support/Portus/settings.json`。

- **加密保险库**：在 **设置 → 安全与备份** 中导出或导入加密的 `.portus-vault` 备份，覆盖主机、密钥库、端口转发与命令片段。
- **云同步**：在 **设置 → 云同步** 中配置 S3 兼容存储或 WebDAV 同步，支持可选端到端加密。
- **旧版迁移**：从 Bulwark 升级时，如果 Portus 配置目录尚不存在，首次启动会自动复制旧设置与本地凭据密钥，原目录保持不变作为备份；已有的 `.bulwark-vault` 文件仍可直接导入。

## 开发与验证

```sh
cargo build --locked
cargo test --locked
```

- 桌面入口与快捷键绑定：[`src/main.rs`](src/main.rs)
- 工作区、抽屉、Docker 与 Git Worktree：[`src/workspace.rs`](src/workspace.rs)、[`src/workspace/`](src/workspace/)
- 终端会话、Shell 集成与触发器：[`src/terminal.rs`](src/terminal.rs)、[`src/terminal/`](src/terminal/)、[`src/shell_integration.rs`](src/shell_integration.rs)
- 内置 SSH、代理、监控与端口转发：[`src/ssh.rs`](src/ssh.rs)、[`src/ssh/`](src/ssh/)、[`src/tunnel.rs`](src/tunnel.rs)
- SFTP 客户端与文件抽屉：[`src/sftp.rs`](src/sftp.rs)、[`src/file_drawer.rs`](src/file_drawer.rs)
- MCP 服务与 Herdr 集成：[`src/mcp.rs`](src/mcp.rs)、[`src/herdr.rs`](src/herdr.rs)
- 云同步、加密备份与自动更新：[`src/sync.rs`](src/sync.rs)、[`src/vault.rs`](src/vault.rs)、[`src/updater.rs`](src/updater.rs)
- 终端组件及网格实现：[`vendor/`](vendor/)
- 浏览器交互原型：[`prototype/index.html`](prototype/index.html)
- 终端输出性能基准及复测方法：[`benchmarks/pty-grid.md`](benchmarks/pty-grid.md)

## 版本发布

将 `Cargo.toml` 和 `Cargo.lock` 中的版本同步后，在包含发布工作流的提交上创建并推送与 Cargo 包版本一致的 `vX.Y.Z` 标签：

```sh
git tag v0.8.1
git push origin v0.8.1
```

[发布工作流](.github/workflows/release.yml) 会在四个平台构建并上传资产到 [GitHub Releases](https://github.com/tyuan511/Portus/releases)。推送到 `main` 的提交会由 [CI 工作流](.github/workflows/ci.yml) 在四个平台运行测试。
