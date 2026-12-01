<p align="center">
  <img src="assets/logo.png" width="112" alt="Portus 图标">
</p>

<h1 align="center">Portus</h1>

<p align="center">原生终端、SSH 和 SFTP 客户端，使用 Rust 和 GPUI 构建，支持 macOS（Apple Silicon 与 Intel）、Windows 和 Linux。</p>

## 产品截图

截图来自 [Portus 交互原型](prototype/index.html)，使用示例数据。

![Portus 原型中的 SSH 终端和 SFTP 文件抽屉](assets/screenshots/ssh-terminal.png)

![按分组展示主机的 Portus 工作台](assets/screenshots/hosts.png)

## 功能

- **终端工作区**支持本地 PTY、多标签、分屏、终端搜索和中文输入。
- **SSH 主机管理**支持快速连接、导入 `~/.ssh/config`、复用密钥或密码，以及通过多级跳板连接。也支持 Telnet、串口和 Mosh。使用 Mosh 时，本机需要有可执行的 `mosh` 命令。
- **SFTP 文件传输**支持在终端右侧的文件抽屉中浏览远程目录、上传和下载文件。
- **端口转发和命令片段**支持本地、远程和 SOCKS 动态转发，并可将常用命令从片段库发送到当前终端。
- **本地 MCP 服务**支持按主机授权、按工具启停，以及在桌面端审批请求、查看会话审计和回放。MCP 服务由 AI 客户端按需以 stdio 拉起，桌面应用不监听端口。

## 从源码运行

需要 Rust 1.98 或更新版本。

```sh
git clone git@github.com:tyuan511/portus.git
cd portus
cargo run --locked
```

各平台构建要求：

- **macOS**：需要带 Metal 工具链的 Xcode。如果构建时提示缺少 Metal 工具链，可运行 `xcodebuild -downloadComponent metalToolchain`。参见 [Apple 的 Xcode 组件安装说明](https://developer.apple.com/documentation/Xcode/downloading-and-installing-additional-xcode-components)。
- **Linux**：需要 Wayland 或 X11 会话，以及支持 Vulkan 或 OpenGL 的 GPU 驱动。构建依赖：`sudo apt install libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libudev-dev clang libclang-dev cmake`。
- **Windows**：需要 MSVC 工具链（Visual Studio Build Tools）。本地终端默认使用 ConPTY。

macOS（Apple Silicon）上的构建已验证，Windows 和 Linux 为首个跨平台版本，欢迎反馈问题。

在应用中按 `⌘T` 新建本地终端，或按 `⌘K` 打开快速连接，输入 SSH 目标，例如 `user@example.com:22`。批量添加主机可以在 **文件 → SSH 主机** 中选择 **导入 SSH Config**。

| 快捷键 | 操作 |
| --- | --- |
| `⌘T` | 新建本地终端 |
| `⌘K` | 打开快速连接 |
| `⌘D` | 分屏 |
| `⌘F` | 搜索终端内容 |
| `⌘⇧E` | 显示或隐藏文件抽屉 |
| `⌘,` | 打开设置 |

## MCP 接入

MCP 只提供 stdio 传输：AI 客户端按需执行 `Portus --mcp-stdio`，服务随客户端退出，桌面应用不监听任何端口。在 **设置 → MCP 服务** 中选择客户端，再点 **复制配置**。使用源码构建时，配置中的启动命令填写二进制的绝对路径。

需要人工审批的命令、活跃会话和审计记录通过桌面应用展示：保持 Portus 运行即可在 **实时会话与审批** 中批准或拒绝；Portus 未运行时，需要审批的请求会被自动拒绝，其余工具不受影响。

主机的默认授权为 **禁止**。可在 **主机授权与策略** 中查看或调整各主机的权限。

## 设置和备份

macOS 上的设置保存在 `~/Library/Application Support/Portus/settings.json`。**设置 → 安全与备份** 可导出或导入加密备份，覆盖主机、密钥库、端口转发和命令片段。新备份使用 `.portus-vault` 扩展名。

从 Bulwark 升级时，如果 Portus 配置目录还不存在，首次启动会把旧设置和本地凭据密钥复制到新目录，旧目录可用作备份。已有的 `.bulwark-vault` 文件仍可导入。

## 开发与验证

```sh
cargo build --locked
cargo test --locked
```

桌面入口在 [`src/main.rs`](src/main.rs)。[`src/workspace.rs`](src/workspace.rs) 管理工作区，[`src/terminal.rs`](src/terminal.rs) 和 [`src/ssh.rs`](src/ssh.rs) 分别处理终端与内置 SSH 会话。终端组件及网格实现位于 [`vendor/`](vendor/)。

可在浏览器中打开 [交互原型](prototype/index.html) 查看界面和操作流程。终端输出性能数据及复测方法见 [PTY 网格基准](benchmarks/pty-grid.md)。

## 版本发布

将 `Cargo.toml` 和 `Cargo.lock` 中的版本同步后，在包含发布工作流的提交上创建并推送 `vX.Y.Z` 标签。标签必须与 Cargo 包版本一致。

```sh
git tag v0.2.0
git push origin v0.2.0
```

[发布工作流](.github/workflows/release.yml) 会在四个平台构建并上传资产到 [GitHub Releases](https://github.com/tyuan511/portus/releases)，Release 正文留空：

| 资产 | 平台 |
| --- | --- |
| `Portus-vX.Y.Z-macos-arm64.dmg` | macOS（Apple Silicon） |
| `Portus-vX.Y.Z-macos-x86_64.dmg` | macOS（Intel） |
| `Portus-vX.Y.Z-windows-x86_64.zip` | Windows x64（解压后运行 `Portus.exe`） |
| `Portus-vX.Y.Z-linux-x86_64.tar.gz` | Linux x64（含 `.desktop` 文件与图标） |

macOS DMG 为 ad-hoc 签名，尚未进行 Apple 公证；Windows 和 Linux 包未签名。推送到 `main` 的提交会由 [CI 工作流](.github/workflows/ci.yml) 在四个平台运行测试。
