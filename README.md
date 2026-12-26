<p align="center">
  <img src="assets/logo.png" width="112" alt="Portus Logo">
</p>

<h1 align="center">Portus</h1>

<p align="center">
  <strong>Native, GPU-accelerated terminal, SSH &amp; SFTP client built in Rust and GPUI.</strong><br>
  A fast, lightweight alternative to Electron-based SSH managers for macOS (Apple Silicon &amp; Intel), Windows, and Linux — with built-in MCP, Herdr agent workflows, Docker ops, and E2EE cloud sync.
</p>

<p align="center">
  <a href="https://portus.fastvibe.dev">Website</a> ·
  <a href="https://github.com/tyuan511/Portus/releases">Downloads</a> ·
  <a href="LICENSE">MIT License</a> ·
  <strong>English</strong> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

## Screenshots

Screenshots are captured from the [Portus interactive prototype](prototype/index.html) using sample data.

![SSH terminal and SFTP file drawer in Portus](assets/screenshots/ssh-terminal.png)

![Portus workbench showing grouped SSH hosts](assets/screenshots/hosts.png)

## Features

### GPU-Accelerated Terminal & Workspace
- **Native GPUI Renderer**: Built in Rust with GPUI for low memory usage and smooth rendering, featuring macOS Liquid Glass styling, adjustable window opacity & Gaussian blur, **20 built-in themes** (10 Dark / 10 Light), bilingual UI (English / Simplified Chinese), font ligatures & fallbacks, CJK / IME input, full SGR attributes, and **Kitty / Sixel inline graphics**.
- **Modern Terminal Protocols**: Full **Kitty Keyboard Protocol** (all 5 flags), automatic **shell integration** (`OSC 7` / `OSC 133` for `zsh`, `bash`, and `fish`), prompt jumping (`⌘↑` / `⌘↓`), copy last command output (`⇧⌘O`), long-command background notifications, and configurable `OSC 52` clipboard limits.
- **Panes, Tabs & Productivity**: Multi-window support, recursive drag-resizable split panes (zoom, equalize, directional navigation), **broadcast input** (`⌥⇧⌘I`), reopen closed tabs (`⇧⌘T`), tab rename & pin protection, **Quake dropdown terminal** (with macOS global hotkey), **workspace presets**, **regex output triggers** (row highlight, notification, bell), regex/case-sensitive search (`⌘F`), multi-line paste guard, clickable soft-wrapped URLs/file paths, and session log export.

### SSH, Multi-Protocol & Server Operations
- **Multi-Protocol Connections**: Built-in SSH (`russh`), **Mosh** (uses local `mosh`), **Telnet**, and **Serial** ports, with `~/.ssh/config` import, reusable encrypted Keychain credentials, and a unified **Quick Connect** palette (`⌘K`) covering ad-hoc targets (with recent history), saved hosts, open tabs, tunnels, and Herdr agents.
- **Advanced SSH Networking & Safety**: Multi-hop **Jump Hosts (`ProxyJump`)**, **SOCKS5 / HTTP / `ProxyCommand`** proxies (including jump first-hop and `~/.ssh/config` import), **SSH Agent Forwarding (`ForwardAgent`)**, **keyboard-interactive (2FA/OTP)** auth, configurable host key verification (`Ask` / `Strict` / `Accept`), keepalive with exponential-backoff auto-reconnect, **production host guardrails**, and lazy SSH session restore.
- **Port Forwarding (SSH Tunneling)**: Local, Remote, and Dynamic SOCKS5 port forwarding, plus one-click local forwarding for remote Docker container ports.
- **Live Telemetry, Docker Drawer & Snippets**: Real-time remote CPU, memory, disk, load, uptime, and latency monitoring; an integrated **Docker drawer** with live searchable container logs and `Shell` / `Start` / `Stop` / `Restart` controls; and a **Command Snippets** drawer (`⇧⌘S`) to dispatch reusable commands into the active terminal.

### Integrated SFTP File Browser
- **Side File Drawer (`⇧⌘E`)**: Browse remote directories alongside active SSH sessions with live file filtering, inline rename, `chmod` permissions editing, and transfer queue progress & cancellation.
- **Drag-and-Drop & Remote Editing**: Drag files or folders in and out for recursive upload/download (or drop files onto an SSH terminal to upload into the active `OSC 7` directory), configure conflict policies (`Ask` / `Overwrite` / `Skip`), and double-click remote files to edit in your local editor with automatic re-upload on save.

### AI Agent Workflows: MCP Server, Herdr & Git Worktrees
- **Built-in Local MCP Server**: Exposes **15 tools** over on-demand `stdio` (`Portus --mcp-stdio`) with zero listening network ports — covering SSH execution, SFTP read/list/write (with diff previews), snippets, active terminal buffer & last command output (`OSC 133`), split panes, and session status/notifications.
- **Human-in-the-Loop Guardrails**: Per-host grants (default **Deny**), TTL-scoped sessions, per-tool toggles, high-risk guard rules, automatic secret redaction, **editable command approvals** with updated audit hashes, **live session takeover**, and full session audit replay.
- **Herdr Agent Provider**: Native NDJSON socket client with live event streaming, a dedicated **Herdr drawer** (`⇧⌘A`), live agent badges (`Working` / `Needs input` / `Done` / `Idle`), jump-to-attention navigation (`⇧⌘U`), and automatic remote Herdr session discovery over SSH.
- **Git Worktree Manager (`⇧⌘G`)**: Create, list, and safely clean up Git worktrees from any base branch, and launch a shell or AI coding CLI (`claude`, `codex`, `gemini`, `opencode`) straight into the new worktree tab.

### Encrypted Vault, Cloud Sync & Auto-Updater
- **Encrypted Vault Backups**: Export and import AES-256-GCM / Argon2 encrypted `.portus-vault` archives covering hosts, keychain credentials, port forwards, and snippets (legacy `.bulwark-vault` import supported).
- **E2EE Cloud Sync**: Sync configuration across devices via **S3-compatible object storage** or **WebDAV** with optional end-to-end encryption, `Overwrite` / `Merge` conflict strategies, and automatic sync.
- **Built-in Auto-Updater**: Checks for updates with SHA-256 verification and mirror-first downloads under **Settings → About**.

## Downloads

Pre-built binaries are published on [GitHub Releases](https://github.com/tyuan511/Portus/releases):

| Asset | Platform |
| --- | --- |
| `Portus-vX.Y.Z-macos-arm64.dmg` | macOS (Apple Silicon) |
| `Portus-vX.Y.Z-macos-x86_64.dmg` | macOS (Intel) |
| `Portus-vX.Y.Z-windows-x86_64.zip` | Windows x64 (extract and run `Portus.exe`) |
| `Portus-vX.Y.Z-linux-x86_64.tar.gz` | Linux x64 (includes `.desktop` entry and icon) |

> [!NOTE]
> macOS DMG installers are signed with an Apple Developer ID certificate and notarized. Windows and Linux packages are currently unsigned.

## Build from Source

Requires **Rust 1.98** or later.

```sh
git clone https://github.com/tyuan511/Portus.git
cd Portus
cargo run --locked
```

Platform build prerequisites:

- **macOS**: Xcode with the Metal toolchain. If the build reports a missing Metal toolchain, run `xcodebuild -downloadComponent metalToolchain` (see [Apple's documentation on downloading additional Xcode components](https://developer.apple.com/documentation/Xcode/downloading-and-installing-additional-xcode-components)).
- **Linux**: A Wayland or X11 session with a Vulkan or OpenGL GPU driver. Build dependencies on Debian/Ubuntu:
  ```sh
  sudo apt install libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev libfontconfig1-dev libudev-dev clang libclang-dev cmake
  ```
- **Windows**: MSVC toolchain (Visual Studio Build Tools). The local terminal uses ConPTY by default.

## Quick Start & Shortcuts

Press `⌘T` to open a local terminal, or `⌘K` to open the unified **Quick Connect** palette to connect to an ad-hoc target (such as `user@example.com:22`), switch tabs, toggle tunnels, or jump to a Herdr agent. Ad-hoc targets are remembered under **Recent** in the palette and the `+` menu. To batch-import existing hosts, go to **File → SSH Hosts → Import SSH Config**.

| Shortcut | Action |
| --- | --- |
| `⌘K` | Open Quick Connect & command palette |
| `⌘T` / `⇧⌘T` | New local terminal / Reopen closed tab |
| `⌘D` / `⇧⌘D` | Split pane vertically / horizontally |
| `⇧⌘↩` | Zoom / unzoom active pane |
| `⌘F` / `⇧⌘O` | Search terminal / Copy last command output |
| `⌘↑` / `⌘↓` | Jump to previous / next shell prompt |
| `⇧⌘E` / `⇧⌘S` / `⇧⌘A` | Toggle SFTP / Snippets / Herdr drawer |
| `⇧⌘G` | New Git Worktree tab |
| `⇧⌘U` | Jump to next agent needing attention |
| `⌥⇧⌘I` | Toggle broadcast input across panes |
| `⌘,` | Open Settings |

> [!TIP]
> Core shortcuts can be customized under **Settings → Shortcuts**, and the system-wide Quake dropdown hotkey can be configured under **Settings → Terminal & Shell**.

## MCP Integration (AI Agents)

Portus runs its **Model Context Protocol (MCP)** server strictly over `stdio`: your AI client spawns `Portus --mcp-stdio` on demand, the process exits when the client closes, and the desktop app never opens a listening network port.

To connect a client, open **Settings → MCP Server**, pick a preset (**Claude Code**, **Codex**, **Antigravity**, **Cursor**, **OpenCode**, or **Pi**), and click **Copy Config**. When building from source, point the command to the absolute path of your compiled `Portus` binary.

| Category | MCP Tools |
| --- | --- |
| **SSH & Execution** | `list_hosts`, `open_host_session`, `execute_command`, `close_host_session` |
| **SFTP** | `sftp_list`, `sftp_read`, `sftp_write` |
| **Snippets** | `list_snippets`, `run_snippet` |
| **Terminal & Agents** | `list_terminal_sessions`, `read_terminal_buffer`, `get_last_command_output`, `open_split_pane`, `set_session_status`, `notify_session` |

> [!IMPORTANT]
> Every host defaults to **Deny**. Configure per-host grants and high-risk guard rules under **Settings → MCP Server → Host Authorization & Policies**. Keep Portus running to review, edit, approve, or take over approval-gated requests in **Live Sessions & Approvals**; when Portus is closed, approval-gated requests are automatically rejected while other allowed tools continue to work.

## Settings, Vault & Cloud Sync

On macOS, settings are stored at `~/Library/Application Support/Portus/settings.json`.

- **Encrypted Vault**: Use **Settings → Security & Vault** to export or import encrypted `.portus-vault` backups (hosts, keychain entries, port forwards, and snippets).
- **Cloud Sync**: Configure S3-compatible or WebDAV sync with optional end-to-end encryption under **Settings → Cloud Sync**.
- **Legacy Migration**: When upgrading from Bulwark, if the Portus config directory does not yet exist, first launch automatically copies legacy settings and local credential keys while leaving the old directory intact as a backup. Existing `.bulwark-vault` files remain importable.

## Development & Benchmarks

```sh
cargo build --locked
cargo test --locked
```

- Desktop entry point & keybindings: [`src/main.rs`](src/main.rs)
- Workspace, drawers, Docker & Git Worktrees: [`src/workspace.rs`](src/workspace.rs), [`src/workspace/`](src/workspace/)
- Terminal session, shell integration & triggers: [`src/terminal.rs`](src/terminal.rs), [`src/terminal/`](src/terminal/), [`src/shell_integration.rs`](src/shell_integration.rs)
- Built-in SSH, proxies, telemetry & tunnels: [`src/ssh.rs`](src/ssh.rs), [`src/ssh/`](src/ssh/), [`src/tunnel.rs`](src/tunnel.rs)
- SFTP client & file drawer: [`src/sftp.rs`](src/sftp.rs), [`src/file_drawer.rs`](src/file_drawer.rs)
- MCP server & Herdr provider: [`src/mcp.rs`](src/mcp.rs), [`src/herdr.rs`](src/herdr.rs)
- Cloud sync, encrypted vault & auto-updater: [`src/sync.rs`](src/sync.rs), [`src/vault.rs`](src/vault.rs), [`src/updater.rs`](src/updater.rs)
- Terminal widget & grid implementation: [`vendor/`](vendor/)
- Interactive UI prototype: [`prototype/index.html`](prototype/index.html)
- Terminal throughput benchmarks & methodology: [`benchmarks/pty-grid.md`](benchmarks/pty-grid.md)

## Release Process

After syncing the version in `Cargo.toml` and `Cargo.lock`, create and push a `vX.Y.Z` tag matching the Cargo package version:

```sh
git tag v0.8.1
git push origin v0.8.1
```

The [release workflow](.github/workflows/release.yml) builds and publishes assets for all four targets to [GitHub Releases](https://github.com/tyuan511/Portus/releases). Pushes to `main` are tested across all four platforms by the [CI workflow](.github/workflows/ci.yml).
