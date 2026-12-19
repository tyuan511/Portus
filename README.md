<p align="center">
  <img src="assets/logo.png" width="112" alt="Portus Logo">
</p>

<h1 align="center">Portus</h1>

<p align="center">
  <strong>Native, GPU-accelerated terminal, SSH &amp; SFTP client built in Rust and GPUI.</strong><br>
  A lightweight native alternative to Electron-based SSH managers for macOS (Apple Silicon &amp; Intel), Windows, and Linux.
</p>

<p align="center">
  <a href="https://portus.fastvibe.dev">Website</a> ·
  <a href="https://github.com/tyuan511/Portus/releases">Downloads</a> ·
  <strong>English</strong> ·
  <a href="README.zh-CN.md">简体中文</a>
</p>

## Screenshots

Screenshots are captured from the [Portus interactive prototype](prototype/index.html) using sample data.

![SSH terminal and SFTP file drawer in Portus](assets/screenshots/ssh-terminal.png)

![Portus workbench showing grouped SSH hosts](assets/screenshots/hosts.png)

## Features

- **GPU-Accelerated Terminal Workspace**: Native local PTY, multi-tab workspace, split panes, terminal search, and CJK / IME input support powered by Rust and GPUI.
- **SSH Host Manager & Multi-Protocol Support**: Quick Connect, `~/.ssh/config` import, reusable SSH keys and credentials, and multi-hop Jump Host (`ProxyJump`) connections. Also supports **Mosh** (requires a local `mosh` executable), **Telnet**, and **Serial** ports.
- **Integrated SFTP File Browser**: Browse remote directories, upload, and download files directly from the side file drawer alongside your active SSH session.
- **Port Forwarding (SSH Tunneling) & Command Snippets**: Configure local, remote, and dynamic SOCKS5 port forwarding, and dispatch saved command snippets straight to the current terminal.
- **Built-in Local MCP Server (Model Context Protocol)**: Let AI agents connect safely with per-host authorization policies, per-tool toggles, desktop human-in-the-loop command approval, session audit logs, and replay. Runs on demand via `stdio` — the desktop app never listens on a network port.
- **Encrypted Vault & Backup**: Export and import encrypted `.portus-vault` backups covering hosts, keystore, port forwards, and snippets.

## Downloads

Pre-built binaries are published on [GitHub Releases](https://github.com/tyuan511/Portus/releases):

| Asset | Platform |
| --- | --- |
| `Portus-vX.Y.Z-macos-arm64.dmg` | macOS (Apple Silicon) |
| `Portus-vX.Y.Z-macos-x86_64.dmg` | macOS (Intel) |
| `Portus-vX.Y.Z-windows-x86_64.zip` | Windows x64 (extract and run `Portus.exe`) |
| `Portus-vX.Y.Z-linux-x86_64.tar.gz` | Linux x64 (includes `.desktop` entry and icon) |

macOS DMG installers are signed with an Apple Developer ID certificate and notarized. Windows and Linux packages are currently unsigned.

## Build from Source

Requires Rust 1.98 or later.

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

macOS (Apple Silicon) builds are verified; Windows and Linux are initial cross-platform releases — bug reports and feedback are welcome.

### Quick Start & Shortcuts

Press `⌘T` to open a local terminal or `⌘K` to open Quick Connect and enter an SSH target such as `user@example.com:22`. Targets you type there are remembered under **Recent** in the palette and in the `+` menu, so an occasional server is one click away without saving it as a host. To batch-import existing hosts, go to **File → SSH Hosts → Import SSH Config**.

| Shortcut | Action |
| --- | --- |
| `⌘T` | New local terminal |
| `⌘K` | Open Quick Connect |
| `⌘D` | Split pane |
| `⌘F` | Search terminal output |
| `⌘⇧E` | Toggle SFTP file drawer |
| `⌘,` | Open Settings |

## MCP Integration (AI Agents)

Portus exposes a local **Model Context Protocol (MCP)** server over `stdio` only: your AI client spawns `Portus --mcp-stdio` on demand, the process exits when the client closes, and the desktop app opens no listening ports. To configure a client, open **Settings → MCP Server**, select your client, and click **Copy Config**. When building from source, point the command to the absolute path of your compiled binary.

Commands requiring human approval, live sessions, and audit logs are managed in the desktop app: keep Portus running to approve or reject requests under **Live Sessions & Approvals**. When Portus is not running, approval-gated requests are automatically rejected while other allowed tools continue to work.

Every host defaults to **Deny**. Review or adjust per-host permissions under **Host Authorization & Policies**.

## Settings & Encrypted Backup

On macOS, settings are stored at `~/Library/Application Support/Portus/settings.json`. Use **Settings → Security & Backup** to export or import encrypted `.portus-vault` backups containing hosts, keystore entries, port forwards, and snippets.

When upgrading from Bulwark, if the Portus config directory does not yet exist, the first launch automatically copies legacy settings and local credential keys to the new directory (leaving the old directory intact as a backup). Existing `.bulwark-vault` files remain importable.

## Development & Benchmarks

```sh
cargo build --locked
cargo test --locked
```

- Desktop entry point: [`src/main.rs`](src/main.rs)
- Workspace manager: [`src/workspace.rs`](src/workspace.rs)
- Terminal & built-in SSH session: [`src/terminal.rs`](src/terminal.rs), [`src/ssh.rs`](src/ssh.rs)
- Terminal widget & grid implementation: [`vendor/`](vendor/)
- Interactive UI prototype: [`prototype/index.html`](prototype/index.html)
- Terminal throughput benchmarks & methodology: [`benchmarks/pty-grid.md`](benchmarks/pty-grid.md)

## Release Process

After syncing the version in `Cargo.toml` and `Cargo.lock`, create and push a `vX.Y.Z` tag matching the Cargo package version:

```sh
git tag v0.3.1
git push origin v0.3.1
```

The [release workflow](.github/workflows/release.yml) builds and publishes assets for all four targets to [GitHub Releases](https://github.com/tyuan511/Portus/releases). Pushes to `main` are tested across all four platforms by the [CI workflow](.github/workflows/ci.yml).

## License

Portus is licensed under the [MIT License](LICENSE).
