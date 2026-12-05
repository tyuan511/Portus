import type { Metadata } from "next";
import {
  BENCHMARKS,
  COMPAT_ITEMS,
  MCP_CLIENTS,
  MCP_TOOLS,
  PERF_STATS,
  PROTOCOLS,
  RELEASES_LATEST_URL,
  REPO_URL,
  SHORTCUTS,
  SHOWCASE_TABS,
  SITE_URL,
  SIZE_COMPARISONS,
  type CompatItem,
  type McpClient,
  type McpOs,
  type McpTool,
  type PlatformId,
  type ProtocolEngine,
  type ReleaseAsset,
  type ShowcaseTab,
  type SizeComparison,
} from "./portus.ts";

export type Locale = "en" | "zh";

export const DEFAULT_LOCALE: Locale = "en";

export function getLocalePath(locale: Locale): string {
  return locale === "zh" ? "/zh" : "/";
}

export function getOppositeLocale(locale: Locale): Locale {
  return locale === "en" ? "zh" : "en";
}

export function buildSiteMetadata(locale: Locale): Metadata {
  const isZh = locale === "zh";
  const path = getLocalePath(locale);
  const url = `${SITE_URL}${path === "/" ? "" : path}`;

  return {
    metadataBase: new URL(SITE_URL),
    title: isZh
      ? "Portus — 为 macOS、Windows 和 Linux 打造的纯 Rust 原生终端与 SSH 工作台"
      : "Portus — Native Rust & GPUI Terminal, SSH, SFTP & MCP Client",
    description: isZh
      ? "基于 Rust 与 GPUI 构建的跨平台原生终端工作台：内置 SSH / Mosh / Telnet / 串口、SFTP 文件抽屉、Docker 实时日志、端口转发与本地 stdio MCP 服务。安装包约 4 MB、常驻内存 43.7 MB，告别 Electron。"
      : "GPU-accelerated native terminal, SSH & SFTP client built in Rust and GPUI for macOS, Windows & Linux — with Mosh, Telnet, Serial, Docker logs, port forwarding, and a built-in stdio MCP server. ~4 MB installer, 43.7 MB RAM.",
    applicationName: "Portus",
    authors: [{ name: "tyuan511", url: "https://github.com/tyuan511" }],
    creator: "tyuan511",
    publisher: "Portus",
    category: "Developer Tools",
    keywords: [
      "Portus",
      "SSH client",
      "SSH 客户端",
      "SFTP",
      "terminal emulator",
      "终端模拟器",
      "Rust",
      "GPUI",
      "GPU-accelerated terminal",
      "MCP server",
      "Model Context Protocol",
      "port forwarding",
      "SSH tunnel",
      "Mosh",
      "Telnet",
      "Serial",
      "macOS SSH",
      "Windows SSH",
      "Linux SSH",
      "Termius alternative",
    ],
    alternates: {
      canonical: path,
      languages: {
        en: "/",
        "zh-CN": "/zh",
        "x-default": "/",
      },
    },
    robots: {
      index: true,
      follow: true,
      googleBot: {
        index: true,
        follow: true,
        "max-image-preview": "large",
        "max-snippet": -1,
        "max-video-preview": -1,
      },
    },
    openGraph: {
      type: "website",
      url,
      siteName: "Portus",
      locale: isZh ? "zh_CN" : "en_US",
      alternateLocale: isZh ? ["en_US"] : ["zh_CN"],
      title: isZh
        ? "Portus — 纯 Rust + GPUI 原生终端、SSH、SFTP 与 MCP 工作台"
        : "Portus — Native Rust & GPUI Terminal, SSH, SFTP & MCP Client",
      description: isZh
        ? "GPU 加速跨平台原生终端与 SSH 工作台：内置 SFTP 文件抽屉、端口转发、Mosh / Telnet / 串口与本地 stdio MCP 服务。安装包约 4 MB，支持 macOS、Windows 与 Linux。"
        : "Native GPU-accelerated terminal & SSH workbench in Rust + GPUI with SFTP drawer, port forwarding, Mosh/Telnet/Serial, and built-in stdio MCP server. ~4 MB installer for macOS, Windows & Linux.",
    },
    twitter: {
      card: "summary_large_image",
      title: isZh
        ? "Portus — 纯 Rust + GPUI 原生终端、SSH、SFTP 与 MCP 工作台"
        : "Portus — Native Rust & GPUI Terminal, SSH, SFTP & MCP Client",
      description: isZh
        ? "GPU 加速跨平台原生终端与 SSH 工作台：内置 SFTP、端口转发、Mosh / 串口与本地 stdio MCP 服务。支持 macOS、Windows 与 Linux。"
        : "GPU-accelerated native terminal & SSH workbench in Rust + GPUI with SFTP, port forwarding, Mosh/Serial, and built-in MCP server for macOS, Windows & Linux.",
    },
  };
}

export function buildSoftwareJsonLd(locale: Locale) {
  const isZh = locale === "zh";
  const path = getLocalePath(locale);
  return {
    "@context": "https://schema.org",
    "@type": "SoftwareApplication",
    name: "Portus",
    inLanguage: isZh ? "zh-CN" : "en",
    applicationCategory: "DeveloperApplication",
    operatingSystem: "macOS, Windows, Linux",
    url: `${SITE_URL}${path === "/" ? "" : path}`,
    downloadUrl: RELEASES_LATEST_URL,
    codeRepository: REPO_URL,
    license: "https://opensource.org/licenses/MIT",
    description: isZh
      ? "基于 Rust 与 GPUI 构建的跨平台原生 GPU 加速终端、SSH 与 SFTP 客户端，内置端口转发、Mosh、串口与本地 stdio MCP 服务，支持 macOS、Windows 与 Linux。"
      : "Native, GPU-accelerated terminal, SSH & SFTP client built in Rust and GPUI — with port forwarding, Mosh, serial, and built-in MCP server for macOS, Windows & Linux.",
    image: `${SITE_URL}/images/screenshots/terminal-dark.png`,
    screenshot: `${SITE_URL}/images/screenshots/terminal-dark.png`,
    sameAs: [REPO_URL],
    offers: {
      "@type": "Offer",
      price: "0",
      priceCurrency: "USD",
    },
    featureList: isZh
      ? [
          "基于 Rust 与 GPUI 的 GPU 加速原生终端模拟器",
          "SSH 主机管理：快速连接、导入 ~/.ssh/config 与多级跳板机",
          "集成 SFTP 文件浏览与并发传输抽屉",
          "本地、远程与 SOCKS5 动态端口转发",
          "支持 Mosh、Telnet 与 Serial 串口协议",
          "内置本地 stdio MCP 服务，支持按主机授权与桌面审批",
          "Argon2id + AES-256-GCM 加密金库备份与恢复",
        ]
      : [
          "GPU-accelerated terminal emulator built with Rust and GPUI",
          "SSH host manager with Quick Connect, ~/.ssh/config import and multi-hop Jump Host",
          "Integrated SFTP file browser drawer",
          "Local, remote and dynamic SOCKS5 port forwarding",
          "Mosh, Telnet and Serial protocol support",
          "Built-in local stdio MCP server with per-host permissions and desktop approval",
          "Encrypted .portus-vault backup and restore",
        ],
  };
}

/* ---------- Localized Release Asset Copy ---------- */

interface AssetCopy {
  archLabel: string;
  description: string;
  buttonLabel: string;
  installNote: string;
  updateNote: string;
}

const ASSET_COPY_EN: Record<PlatformId, AssetCopy> = {
  "macos-arm64": {
    archLabel: "Apple Silicon (M1 – M4)",
    description: "For M1 / M2 / M3 / M4 Macs with native Metal GPU acceleration",
    buttonLabel: "Download for macOS (Apple Silicon)",
    installNote: "Open the disk image and drag Portus into your Applications folder.",
    updateNote: "Signed with Apple Developer ID & notarized; supports in-app update checks",
  },
  "macos-x86_64": {
    archLabel: "Intel Processor",
    description: "Native DMG package for Intel-based Macs",
    buttonLabel: "Download for macOS (Intel)",
    installNote: "Open the disk image and drag Portus into your Applications folder.",
    updateNote: "Signed with Apple Developer ID & notarized; supports in-app update checks",
  },
  "windows-x86_64": {
    archLabel: "Windows 10 / 11 (64-bit)",
    description: "Extract and run Portus.exe; uses native ConPTY by default",
    buttonLabel: "Download for Windows (x64)",
    installNote: "Extract the archive and run Portus.exe directly. Local terminals use native ConPTY.",
    updateNote: "Guides you to the release page when a newer version is available",
  },
  "linux-x86_64": {
    archLabel: "Wayland / X11 (64-bit)",
    description: "Includes .desktop entry and icon; supports Wayland / X11 + Vulkan / OpenGL",
    buttonLabel: "Download for Linux (x64)",
    installNote: "Extract the tarball and run the Portus binary (includes .desktop shortcut and icon).",
    updateNote: "Guides you to the release page when a newer version is available",
  },
};

export function localizeReleaseAsset(asset: ReleaseAsset, locale: Locale): ReleaseAsset {
  if (locale === "zh") return asset;
  const copy = ASSET_COPY_EN[asset.id];
  return copy ? { ...asset, ...copy } : asset;
}

/* ---------- Localized Showcase Tabs ---------- */

const SHOWCASE_TABS_EN: ShowcaseTab[] = [
  {
    id: "terminal",
    shortLabel: "Terminal Workspace",
    label: "GPU-Accelerated Terminal & Multi-Tab Workspace",
    imageDark: "/images/screenshots/terminal-dark.png",
    imageLight: "/images/screenshots/terminal-light.png",
    alt: "Portus native GPUI terminal workspace screenshot showing service status, Docker containers, Git graph, and access logs in JetBrains Mono",
    caption:
      "Powered by GPUI and a patched alacritty_terminal grid engine, rendering JetBrains Mono ligatures, 256-color status bars, multi-tab sessions, split panes, SFTP drawer, and snippets natively.",
    hotspots: [
      { x: 24, y: 2.5, label: "Multi-tab bar · Switch freely between local PTY and SSH sessions" },
      { x: 91, y: 2.5, label: "⌘K Quick Connect · Enter user@host:port or search saved hosts" },
      { x: 35, y: 40, label: "GPU-accelerated terminal grid · Ligatures, CJK IME & ⌘F search" },
      { x: 89, y: 97.6, label: "Quick drawers · Toggle splits, SFTP file browser & snippets" },
    ],
  },
  {
    id: "hosts",
    shortLabel: "Multi-Protocol Hosts",
    label: "Multi-Protocol Hosts & Asset Workbench",
    imageDark: "/images/screenshots/hosts-dark.png",
    imageLight: "/images/screenshots/hosts-light.png",
    alt: "Portus native host manager screenshot showing grouped SSH, Mosh, Telnet, and Serial host cards",
    caption:
      "Organize hosts, keystores, port forwards, and snippets by Edge & Hardware, Production, or Staging & Kubernetes — with one-click ~/.ssh/config import and protocol filters.",
    hotspots: [
      { x: 8.5, y: 22, label: "Asset sidebar · Unified hosts, keys, port forwards & snippets" },
      { x: 31, y: 15.6, label: "Instant filter by SSH, Mosh, Telnet, or Serial protocol" },
      { x: 84, y: 8.2, label: "Import ~/.ssh/config in one click & switch card/list views" },
      { x: 52, y: 49, label: "Grouped host cards · Protocol badges, custom icons & tags" },
    ],
  },
  {
    id: "themes",
    shortLabel: "Themes & Glass",
    label: "20 Built-in Themes & Translucent Window",
    imageDark: "/images/screenshots/settings-dark.png",
    imageLight: "/images/screenshots/settings-light.png",
    alt: "Portus native settings screenshot showing 10 dark and 10 light built-in terminal themes and window opacity control",
    caption:
      "Includes 10 dark and 10 light curated themes (Graphite, Paper, Midnight, Nord, Dracula, One Dark, Gruvbox, Rosé Pine, and more), 50%–100% native window blur, and bilingual UI.",
    hotspots: [
      { x: 25, y: 28, label: "Settings sidebar · Appearance, Terminal, Connection, MCP, Sync & Vault" },
      { x: 84, y: 22.5, label: "Dark (10) / Light (10) theme groups with live preview" },
      { x: 63, y: 39, label: "20 curated palettes · Sync app chrome and terminal colors together" },
      { x: 63, y: 69, label: "Opacity slider · Enables native macOS Gaussian blur below 100%" },
    ],
  },
];

export function getShowcaseTabs(locale: Locale): ShowcaseTab[] {
  return locale === "zh" ? SHOWCASE_TABS : SHOWCASE_TABS_EN;
}

/* ---------- Localized Protocols & Engines ---------- */

export type LocalizedProtocolCategory = "all" | "remote" | "transfer" | "local";

const PROTOCOLS_EN: Array<Omit<ProtocolEngine, "category"> & { categoryKey: Exclude<LocalizedProtocolCategory, "all"> }> = [
  {
    id: "ssh",
    name: "SSH (russh)",
    short: "SSH",
    categoryKey: "remote",
    badge: "Pure Rust Async Engine",
    protocols: ["SSHv2", "ProxyJump", "Ed25519"],
    capabilities: [
      "Pure Rust async russh implementation with zero external OpenSSH process overhead",
      "Multi-hop Jump Host (ProxyJump) chains and reusable keystore credentials",
      "One-click ~/.ssh/config import and ⌘K Quick Connect for user@host:port",
      "Live round-trip latency and remote CPU / memory / disk telemetry bar",
    ],
  },
  {
    id: "mosh",
    name: "Mosh Roaming",
    short: "Mosh",
    categoryKey: "remote",
    badge: "Loss-Resilient",
    protocols: ["UDP", "Roaming", "Local Echo"],
    capabilities: [
      "Pairs with your local mosh binary so high-packet-loss links stay responsive",
      "Survives Wi-Fi / cellular switches and laptop sleep without dropping sessions",
      "Predictive local echo keeps typing snappy across high-latency continents",
      "Managed alongside SSH hosts in the same groups, tabs, and Quick Connect",
    ],
  },
  {
    id: "telnet",
    name: "Telnet",
    short: "Telnet",
    categoryKey: "remote",
    badge: "Network Gear Ready",
    protocols: ["TCP", "NVT", "Legacy"],
    capabilities: [
      "Built for legacy switches, routers, and industrial management consoles",
      "Full Telnet option negotiation and terminal window resize sync",
      "Shares host groups, tabs, and split panes with your SSH workspace",
      "Dispatch inspection and diagnostic command snippets in one click",
    ],
  },
  {
    id: "serial",
    name: "Serial Console",
    short: "Serial",
    categoryKey: "remote",
    badge: "Hardware / Embedded",
    protocols: ["RS-232", "USB-TTL", "115200"],
    capabilities: [
      "Auto-discovers /dev/cu.*, /dev/ttyUSB*, and Windows COM serial ports",
      "Configurable baud rate, data bits, stop bits, parity, and flow control",
      "Connect directly to rack switch consoles, routers, and embedded boards",
      "Full GPU-accelerated rendering, scrollback search, and CJK output support",
    ],
  },
  {
    id: "sftp",
    name: "SFTP File Drawer",
    short: "SFTP",
    categoryKey: "transfer",
    badge: "256 KiB × 4 Parallel",
    protocols: ["SFTP v3", "Drag & Drop"],
    capabilities: [
      "Press ⌘⇧E beside any terminal to browse remote directories without leaving your shell",
      "256 KiB 4-way concurrent chunked transfers for fast uploads and downloads",
      "Drag local files to upload; click remote files to inject their full path into the terminal",
      "Reuses the active SSH encrypted channel with zero extra authentication",
    ],
  },
  {
    id: "docker",
    name: "Docker Live Logs",
    short: "Docker",
    categoryKey: "transfer",
    badge: "Virtualized Log Stream",
    protocols: ["Containers", "Live Tail"],
    capabilities: [
      "Inspect remote host containers right beside your active SSH terminal",
      "Virtualized log streaming keeps memory low even across tens of thousands of lines",
      "View container status, port mappings, and non-zero exit details at a glance",
      "Pair with split panes to tail logs while deploying or restarting services",
    ],
  },
  {
    id: "tunnels",
    name: "Port Forwarding",
    short: "Tunnels",
    categoryKey: "transfer",
    badge: "L / R / SOCKS5",
    protocols: ["Local -L", "Remote -R", "SOCKS5 -D"],
    capabilities: [
      "Manage Local (-L) and Remote (-R) forwarding rules visually in one place",
      "Built-in SOCKS5 (-D) dynamic proxy tunnel for private internal services & DBs",
      "Rules are encrypted and backed up inside your AES-256-GCM .portus-vault",
      "Live status bar counter lets you toggle active tunnels in a single click",
    ],
  },
  {
    id: "local-mcp",
    name: "Local PTY & MCP",
    short: "PTY / MCP",
    categoryKey: "local",
    badge: "GPU Terminal + AI",
    protocols: ["PTY / ConPTY", "stdio MCP"],
    capabilities: [
      "Native macOS/Linux PTY and Windows ConPTY with multi-tab split panes",
      "Patched alacritty_terminal + off-lock CoreText shaping with full CJK IME support",
      "Local stdio MCP server opens zero network ports; hosts default to Deny",
      "Desktop approval modal for sensitive commands with full audit logs & replay",
    ],
  },
];

export function getProtocolCategoryOptions(locale: Locale): Array<{ id: LocalizedProtocolCategory; label: string }> {
  if (locale === "zh") {
    return [
      { id: "all", label: "全部" },
      { id: "remote", label: "远程协议" },
      { id: "transfer", label: "传输与容器" },
      { id: "local", label: "本地与扩展" },
    ];
  }
  return [
    { id: "all", label: "All" },
    { id: "remote", label: "Remote" },
    { id: "transfer", label: "Transfer & Docker" },
    { id: "local", label: "Local & AI" },
  ];
}

function zhCategoryToKey(cat: ProtocolEngine["category"]): Exclude<LocalizedProtocolCategory, "all"> {
  if (cat === "远程协议") return "remote";
  if (cat === "传输与容器") return "transfer";
  return "local";
}

export interface LocalizedProtocolEngine extends ProtocolEngine {
  categoryKey: Exclude<LocalizedProtocolCategory, "all">;
}

export function getProtocols(locale: Locale): LocalizedProtocolEngine[] {
  if (locale === "zh") {
    return PROTOCOLS.map((p) => ({
      ...p,
      categoryKey: zhCategoryToKey(p.category),
    }));
  }
  return PROTOCOLS_EN.map((p) => ({
    ...p,
    category: "远程协议",
  }));
}

export function getCompatItems(locale: Locale): CompatItem[] {
  if (locale === "zh") return COMPAT_ITEMS;
  return [
    { name: "~/.ssh/config", note: "Parse and import existing SSH hosts and jump rules" },
    { name: "Ed25519 / RSA Keys", note: "Centralized keystore shared across hosts" },
    { name: ".portus-vault", note: "Argon2id + AES-256-GCM encrypted migration bundle" },
    { name: ".bulwark-vault", note: "Seamless import of legacy Bulwark encrypted backups" },
    { name: "zsh / bash / ConPTY", note: "Native local shell support on all three OSes" },
    { name: "Claude / Cursor / Codex", note: "One-click standard stdio MCP integration" },
  ];
}

export function getMcpTools(locale: Locale): McpTool[] {
  if (locale === "zh") return MCP_TOOLS;
  return [
    { name: "list_hosts", desc: "List hosts authorized for AI access" },
    { name: "list_snippets", desc: "Query saved operations & troubleshooting snippets" },
    { name: "open_host_session", desc: "Open a policy-checked remote SSH session", highlight: true },
    { name: "close_host_session", desc: "Explicitly close and release a remote session" },
    { name: "execute_command", desc: "Run command after policy check & desktop human approval", highlight: true },
    { name: "run_snippet", desc: "Execute a saved command snippet after approval" },
    { name: "sftp_list", desc: "List remote directory entries and file metadata" },
    { name: "sftp_read", desc: "Read-only fetch of remote config or log files" },
    { name: "sftp_write", desc: "Write to an authorized remote path after approval", highlight: true },
    { name: "list_terminal_sessions", desc: "Inspect active terminal sessions in desktop app" },
    { name: "open_split_pane", desc: "Open a split pane in the desktop app for diagnostics" },
    { name: "notify_session", desc: "Push task progress and alerts to the desktop app" },
    { name: "set_session_status", desc: "Update session status indicator in desktop UI" },
  ];
}

export function getMcpClients(locale: Locale): McpClient[] {
  if (locale === "zh") return MCP_CLIENTS;
  return MCP_CLIENTS.map((client) =>
    client.id === "claude-code"
      ? {
          ...client,
          path: {
            macos: "Run once in Terminal",
            windows: "Run once in PowerShell",
            linux: "Run once in Terminal",
          } satisfies Record<McpOs, string>,
        }
      : client,
  );
}

export function getSizeComparisons(locale: Locale): SizeComparison[] {
  if (locale === "zh") return SIZE_COMPARISONS;
  return [
    { label: "Portus", note: "Single Rust binary · Built-in SSH / SFTP / Docker / MCP", rangeMb: null },
    { label: "Electron-based SSH Terminals", note: "Tabby / Electerm, bundling Chromium + Node runtime", rangeMb: [110, 240] },
    { label: "Heavy Cross-Platform SSH Suites", note: "Termius & suites bundling multiple runtimes & sync daemons", rangeMb: [160, 360] },
  ];
}

export function getBenchmarks(locale: Locale) {
  if (locale === "zh") return BENCHMARKS;
  return [
    {
      title: "3 B Micro-Chunk Grid::feed",
      baselineTime: "1071.3 ms",
      portusTime: "621.1 ms",
      gain: "42.0% faster",
      portusPercent: 58,
    },
    {
      title: "96 B Line Output Grid::feed",
      baselineTime: "660.2 ms",
      portusTime: "367.3 ms",
      gain: "44.4% faster",
      portusPercent: 55.6,
    },
    {
      title: "Real SSH 64 KiB Bulk Write",
      baselineTime: "1.208 s",
      portusTime: "0.616 s",
      gain: "49.0% faster",
      portusPercent: 51,
    },
  ];
}

export function getShortcuts(locale: Locale) {
  if (locale === "zh") return SHORTCUTS;
  return [
    { label: "New local terminal tab", keys: "⌘T" },
    { label: "Open Quick Connect (user@host:port)", keys: "⌘K" },
    { label: "Split active workspace pane", keys: "⌘D" },
    { label: "Search terminal output", keys: "⌘F" },
    { label: "Toggle SFTP file drawer", keys: "⌘⇧E" },
    { label: "Open Settings (MCP & Vault)", keys: "⌘," },
  ];
}

/* ---------- Full Section Copy Dictionary ---------- */

export const SITE_COPY = {
  en: {
    nav: {
      homeAria: "Portus Home",
      logoAlt: "Portus Logo",
      navAria: "Page navigation",
      links: [
        { href: "#showcase", id: "showcase", label: "Tour" },
        { href: "#protocols", id: "protocols", label: "Engines" },
        { href: "#features", id: "features", label: "Features" },
        { href: "#performance", id: "performance", label: "Benchmarks" },
        { href: "#mcp", id: "mcp", label: "MCP" },
        { href: "#download", id: "download", label: "Download" },
      ],
      github: "GitHub",
      download: "Download",
      langLabel: "中文",
      langAria: "Switch to Simplified Chinese",
      themeLight: "Switch to light mode",
      themeDark: "Switch to dark mode",
    },
    hero: {
      badgeSuffix: "Pure Rust + GPUI Native · SSH / SFTP / Docker & stdio MCP",
      headlinePrefix: "Pure Rust native terminal,",
      phrases: (sizeRounded: number) => [
        { id: "protocols", text: "built for SSH, Mosh & Serial." },
        { id: "size", text: `packaged in ≈${sizeRounded} MB.` },
        { id: "memory", text: `running in ${Math.round(PERF_STATS.memoryResidentMb)} MB RAM.` },
      ],
      subtitle:
        "Built with Rust and GPUI — ditch bloated Electron wrappers. Multi-tab splits, SFTP file drawer, live Docker logs, port forwarding, and local stdio MCP approvals compiled into one native binary.",
      selectPlatform: "Choose platform",
      allPackages: "All installers",
      tablistAria: "Switch Portus native screenshots",
      tabBadges: {
        terminal: "JetBrains Mono · GPUI",
        hosts: "SSH · Mosh · Serial",
        themes: "20 Themes",
      } as Record<string, string>,
      screenshotHint: "Real macOS capture · Hover blue pins to inspect",
      stats: [
        { unit: "Modules", label: "Built-in protocol & workspace engines" },
        { unit: "MiB", label: "macOS installer · Tiny footprint" },
        { unit: "MB", label: "Resident RAM · No Electron overhead" },
        { unit: "%", label: "Lower grid latency vs upstream alacritty" },
      ],
    },
    protocols: {
      kicker: "Built-in Native Engines",
      titleLead: "Multi-protocol & workspace engines, ",
      titleMuted: "ready out of the box",
      desc: "From async SSH jump hosts to 4-stream SFTP, Docker log tailing, and Serial console — statically compiled into a single native binary.",
      svgAria: "Portus protocol and engine constellation",
      prevAria: "Previous engine",
      nextAria: "Next engine",
      footnote:
        "Powered by async russh, 256 KiB 4-stream SFTP, and a bounded Tokio pool. Mosh integrates with your local mosh binary.",
    },
    features: {
      kicker: "Core Capabilities",
      titleLead: "Crafted for speed, ",
      titleMuted: "hardened for trust",
      desc: "Everyday workflows refined around terminal speed, multi-hop debugging, SFTP transfers, and safe AI collaboration. Every card below is interactive.",
      sideNote: "Plus live Docker logs, CJK IME, and multi-tab split panes",
      cards: [
        {
          id: "feat-mcp-guard",
          title: "MCP Policy Guard & Command Approval",
          description:
            "Hosts default to Deny. Destructive commands are blocked outright; mutating actions pause for desktop human approval and audit logging.",
        },
        {
          id: "feat-topology",
          title: "Multi-Hop Jump Hosts & Port Forwarding",
          description:
            "Built-in async russh engine with ProxyJump chains plus visual Local, Remote, and dynamic SOCKS5 tunnel management.",
        },
        {
          id: "feat-sftp",
          title: "SFTP File Drawer & Path Injection",
          description:
            "Press ⌘⇧E beside any terminal to browse remote files, transfer across 4 concurrent 256 KiB streams, and click to paste paths.",
        },
        {
          id: "feat-vault",
          title: "AES-256-GCM Encrypted Vault & Shortcuts",
          description:
            "Export .portus-vault backups with Argon2id (mmap with immediate release) and AES-256-GCM, paired with a native keyboard workflow.",
        },
      ],
      migrationTitle: "Seamless Migration",
      migrationSubtitle: "Take over your existing SSH setup instantly",
    },
    mcpGuard: {
      presets: [
        { label: "rm -rf Danger", cmd: "rm -rf /var/www/api/logs/*" },
        { label: "Restart Service (Approve)", cmd: "systemctl restart portus-api" },
        { label: "Read-only Tail", cmd: "tail -n 50 /var/www/api/logs/err.log" },
        { label: "Containers", cmd: "docker ps --format 'table {{.Names}}\\t{{.Status}}'" },
      ],
      inputAria: "Enter a command to simulate MCP policy check",
      simulate: "Simulate",
      emptyHint: "Pick a preset above or enter a command to preview MCP guardrails & desktop approval",
      modalAria: "MCP desktop approval dialog",
      reject: "Reject",
      approve: "Approve & Run",
      blockedTitle: "Blocked by Policy · Destructive Command",
      blockedDetail: "High-risk delete or shutdown command was blocked by host policy before execution.",
      approvalTitle: "Waiting for Desktop Approval",
      approvalDetail: "This command mutates remote state and requires approval in Portus Live Sessions & Approvals.",
      allowedTitle: "Read-only · Policy Allowed",
      allowedDetail: "prod-api-01 read-only inspection authorized · 14.2 ms · logged to audit trail",
      rejectedTitle: "Approval Request Rejected",
      rejectedDetail: "Rejection returned to the MCP client; no command was executed on the remote host.",
      approvedTitle: "Approved & Completed",
      approvedDetail: "Exit code 0 · 86 ms · full output archived in session audit replay.",
    },
    jumpHost: {
      zoomOutAria: "Zoom out",
      zoomInAria: "Zoom in",
      tunnels: "Tunnels",
      copied: "Copied",
      sshConfig: "SSH Config",
      svgAria: "Interactive draggable Jump Host and port-forwarding topology",
      draggingPrefix: "Moving",
      draggingSuffix: "· ProxyJump route auto-updated",
      hint: "Drag nodes · Hover to trace ProxyJump paths",
    },
    sftpDrawer: {
      upAria: "Parent directory",
      uploading: "4× Parallel Uploading…",
      reupload: "Upload Again",
      upload: "Simulate Drag Upload",
      streamsLabel: "256 KiB × 4 streams",
      colName: "Name",
      colPerm: "Permissions",
      colSize: "Size",
      hintLeft: "Click folder to open · click file to paste path into terminal",
      hintRight: "⌘⇧E toggle drawer",
      injectedTitle: "Injected at terminal cursor",
      close: "Close",
    },
    vaultDemo: {
      vaultTab: "Encrypted Vault",
      shortcutsTab: "Shortcuts",
      backToScope: "Back to Scope",
      inspectSchema: "Inspect Schema",
      tryPalette: "Try ⌘K",
      copied: "Copied",
      copy: "Copy",
      cipherLabel: "AES-GCM Cipher",
      itemsLabel: "Items Ready",
      ramLabel: "Key RAM Retained",
      scopes: [
        { id: "hosts", label: "SSH / Mosh / Serial Hosts", count: 6, note: "Jump & groups" },
        { id: "keys", label: "Keystore & Credentials", count: 4, note: "Ed25519 / RSA" },
        { id: "tunnels", label: "Port Forwarding Rules", count: 3, note: "L / R / SOCKS5" },
        { id: "snippets", label: "Command Snippets", count: 5, note: "1-click send" },
      ],
    },
    performance: {
      kicker: "Small & Fast",
      titleLead: "Tiny enough to forget, ",
      titleMuted: "fast enough to feel instant",
      desc: "Statically compiled Rust + GPUI GPU rendering benchmarked head-to-head against Electron terminals, 16 MiB stress output, and real SSH A/B throughput.",
      chips: ["Rust + GPUI", "Zero Electron", "Metal Double-Buffer", "SIMD memchr3"],
      benchTitle: "16 MiB Stress Output & Real SSH A/B Benchmarks",
      benchSub:
        "Apple M2 · 120×40 grid · 8,388,608 lines (24 MiB PTY stream) · median latency vs upstream alacritty_terminal 0.26.0",
      benchLink: "Full report & commands",
      upstream: "Upstream",
      memLabel: "Resident Memory",
      memBadge: `Electron apps ~${PERF_STATS.competitorMemoryRange}`,
      memDetail:
        "Typical Electron SSH clients consume hundreds of MB at idle; Portus uses a fraction of that even across multi-tab split workspaces.",
      sizeLabel: "Installer Size",
      sizeBadge: "Competitors ~110–360 MB",
      sizeDetail:
        "No bundled Chromium or Node. SSH, SFTP, port forwarding, Docker logs, and MCP all compile into one compact native binary.",
      sshLabel: "Real SSH Throughput",
      sshBadge: "vs upstream alacritty",
      sshDetail:
        "49.0% lower latency on 64 KiB real SSH bulk writes vs upstream alacritty_terminal 0.26.0, keeping massive log streams silky smooth.",
    },
    sizeRace: {
      title: "Installer Size Comparison",
      subtitle: "No Electron, no Chromium runtime — nearly two orders of magnitude smaller than popular cross-platform SSH clients",
      replay: "Replay",
      portusNote: "Single Rust binary · Built-in SSH / SFTP / Docker / MCP",
    },
    mcp: {
      kicker: "Agent-Ready · stdio MCP",
      titleLead: "No bloated AI sidebar — ",
      titleMuted: "native built-in local MCP",
      desc: "Spawned on demand over stdio by Claude, Cursor, Codex, and more. Zero listening ports, per-host authorization, desktop approval modals, and audit replay.",
      replayHeader: "Agent Session Replay · Desktop Approval & Audit",
      replay: "Replay",
      calling: "Agent running…",
      steps: [
        { kind: "user" as const, text: "Investigate why API latency spiked on prod-api-01; check service status and recent error logs." },
        {
          kind: "tool" as const,
          name: "open_host_session",
          args: '{ "host": "prod-api-01" }',
          result: "→ Host authorized · Controlled SSH session opened via bastion-hk",
        },
        {
          kind: "tool" as const,
          name: "execute_command",
          args: '{ "cmd": "systemctl status portus-api && tail -n 50 /var/www/api/logs/err.log" }',
          result: "→ Approved in desktop modal · 34 ms · recorded in audit log",
          badge: "Desktop Approved",
        },
        {
          kind: "agent" as const,
          text: "Root cause found: redis-cache hit maxclients at 09:10, queueing api-gateway retries. Increase maxclients and reload gracefully.",
        },
      ],
      clientsAria: "MCP Clients",
      copied: "Copied",
      copy: "Copy",
      footerPrefix: "Pure",
      footerSuffix: "with zero listening ports; new hosts default to Deny and approval-gated calls auto-reject when Portus is closed.",
      toolsTitle: (n: number) => `${n} Built-in Tools`,
      toolsSubtitle: "Toggle independently per host and per tool",
    },
    download: {
      kickerPrefix: "Download",
      title: "Native Everywhere",
      subtitleFallback: "Showing bundled fallback release; view latest packages on",
      subtitleLive: "Verified official packages synced from",
      subtitleSuffix: " — direct downloads with SHA-256 verification.",
      allReleases: "All releases",
      unverifiedPrefix: "Mirrors reported a newer tag",
      unverifiedMid: "that could not yet be verified against GitHub.",
      unverifiedAction: "Verify on GitHub",
      emptyState: "No installers available for this tag. Please check GitHub Releases.",
      recommended: "Recommended",
      archTabAria: "Select macOS architecture",
      downloadMac: (arch: "macos-arm64" | "macos-x86_64") =>
        `Download for ${arch === "macos-arm64" ? "Apple Silicon" : "Intel"}`,
      downloadOther: "Download Installer",
      mirrorSummary: "Slow GitHub download? Try a mirror",
      mirrorNote: "Verify integrity with the SHA-256 checksum below after downloading from a mirror.",
      copyShaAria: (fileName: string) => `Copy SHA-256 for ${fileName}`,
      copied: "Copied",
      copy: "Copy",
    },
    footer: {
      tagline: "Native Rust + GPUI terminal, SSH, SFTP & local MCP workbench · macOS / Windows / Linux",
      links: [
        { href: "#protocols", label: "Engines" },
        { href: "#features", label: "Features" },
        { href: "#performance", label: "Benchmarks" },
        { href: "#mcp", label: "MCP" },
        { href: "#download", label: "Download" },
      ],
      releases: "Releases",
      github: "GitHub",
    },
    palette: {
      dialogAria: "Command palette",
      searchAria: "Search commands",
      placeholder: "Search protocols, features, installers…",
      empty: (q: string) => `No commands matching "${q}"`,
      groups: {
        jump: "Navigate",
        feature: "Features",
        protocol: "Engines",
        download: "Download",
        appearance: "Appearance",
        links: "Links",
      },
      jumps: {
        top: "Back to top",
        showcase: "Product screenshots",
        protocols: "Multi-protocol & workspace engines",
        features: "Interactive feature demos",
        performance: "Size & benchmark numbers",
        mcp: "Local stdio MCP setup",
        download: "Download installers",
      },
      features: {
        guard: "MCP Policy Guard & Command Approval",
        topology: "Multi-Hop Jump Hosts & Port Forwarding",
        sftp: "SFTP File Drawer & Path Injection",
        vault: "AES-256-GCM Encrypted Vault & Shortcuts",
      },
      toggleTheme: "Toggle light / dark theme",
      toggleLang: "切换到简体中文",
      githubRepo: "GitHub Repository",
      allReleases: "All Releases",
      hintSelect: "Select",
      hintOpen: "Open",
      hintFoot: "Just like ⌘K Quick Connect inside Portus",
    },
  },
  zh: {
    nav: {
      homeAria: "Portus 首页",
      logoAlt: "Portus 图标",
      navAria: "页面导航",
      links: [
        { href: "#showcase", id: "showcase", label: "产品实景" },
        { href: "#protocols", id: "protocols", label: "多协议引擎" },
        { href: "#features", id: "features", label: "核心能力" },
        { href: "#performance", id: "performance", label: "体积与性能" },
        { href: "#mcp", id: "mcp", label: "MCP" },
        { href: "#download", id: "download", label: "下载" },
      ],
      github: "GitHub",
      download: "下载",
      langLabel: "EN",
      langAria: "Switch to English",
      themeLight: "切换为浅色模式",
      themeDark: "切换为深色模式",
    },
    hero: {
      badgeSuffix: "纯 Rust + GPUI 原生构建 · SSH / SFTP / Docker & stdio MCP",
      headlinePrefix: "纯 Rust 原生终端工作台，",
      phrases: (sizeRounded: number) => [
        { id: "protocols", text: "直连 SSH / Mosh / 串口。" },
        { id: "size", text: `安装包只有 ≈${sizeRounded} MB。` },
        { id: "memory", text: `常驻内存仅 ${Math.round(PERF_STATS.memoryResidentMb)} MB。` },
      ],
      subtitle:
        "基于 Rust 与 GPUI 构建，告别臃肿的 Electron 套壳终端。多标签分屏、SFTP 文件抽屉、Docker 实时日志、端口转发与本地 stdio MCP 审批通道全部静态编译进一个原生二进制。",
      selectPlatform: "选择平台下载",
      allPackages: "全部平台安装包",
      tablistAria: "切换 Portus 原生真实界面",
      tabBadges: {
        terminal: "JetBrains Mono · GPUI",
        hosts: "SSH · Mosh · Serial",
        themes: "深浅 20 套",
      } as Record<string, string>,
      screenshotHint: "macOS 真实运行截图 · 悬停蓝色标记点查看能力",
      stats: [
        { unit: "大模块", label: "内置原生协议与工作区引擎" },
        { unit: "MiB", label: "macOS 安装包 · 远小于竞品" },
        { unit: "MB", label: "常驻内存 · 告别 Electron 套壳" },
        { unit: "%", label: "对比上游 alacritty 网格耗时" },
      ],
    },
    protocols: {
      kicker: "Built-in Native Engines",
      titleLead: "多协议与工作区引擎，",
      titleMuted: "开箱即连",
      desc: "从异步 SSH 跳板机到 SFTP 四路并发、Docker 日志流与串口 Console，全部静态编译进单个二进制。",
      svgAria: "Portus 协议与引擎星环",
      prevAria: "上一个模块",
      nextAria: "下一个模块",
      footnote:
        "内置异步 russh 引擎、256 KiB 四路并发 SFTP 与有界 Tokio 工作池；使用 Mosh 时协同本机可执行 mosh 客户端。",
    },
    features: {
      kicker: "Core Capabilities",
      titleLead: "把顺手与安全感，",
      titleMuted: "做到细节里",
      desc: "围绕日常终端连接、多跳排障、文件传输与 AI 协同打磨的核心工作流。下方每张卡片都可以直接上手操作。",
      sideNote: "同时内置 Docker 实时日志、中文 IME 与多标签分屏",
      cards: [
        {
          id: "feat-mcp-guard",
          title: "MCP 策略审批与高危命令拦截",
          description:
            "按主机默认禁止授权，破坏性指令直接拦截，修改类命令经桌面端弹窗人工批准后放行并记录审计。",
        },
        {
          id: "feat-topology",
          title: "多级跳板机与端口转发拓扑",
          description:
            "内置异步 russh 引擎，支持 ProxyJump 多跳代理、Local / Remote / SOCKS5 隧道统一托管与配置导出。",
        },
        {
          id: "feat-sftp",
          title: "SFTP 文件抽屉与路径注入",
          description:
            "⌘⇧E 随时在终端右侧浏览远端目录，256 KiB 四路并发上传下载，点击远端文件一键注入完整路径。",
        },
        {
          id: "feat-vault",
          title: "AES-256-GCM 加密金库与快捷键",
          description:
            "使用 Argon2id（mmap 派生即时释放）与 AES-256-GCM 导出 .portus-vault 加密迁移包，原生键盘流操作。",
        },
      ],
      migrationTitle: "无缝迁移已有配置",
      migrationSubtitle: "即刻接管日常 SSH 环境",
    },
    mcpGuard: {
      presets: [
        { label: "rm -rf 高危", cmd: "rm -rf /var/www/api/logs/*" },
        { label: "重启服务 (审批)", cmd: "systemctl restart portus-api" },
        { label: "只读查日志", cmd: "tail -n 50 /var/www/api/logs/err.log" },
        { label: "容器列表", cmd: "docker ps --format 'table {{.Names}}\\t{{.Status}}'" },
      ],
      inputAria: "输入模拟 MCP 执行的命令",
      simulate: "模拟调用",
      emptyHint: "点击上方预设或输入命令，体验 MCP 策略拦截与桌面弹窗审批",
      modalAria: "MCP 桌面实时审批",
      reject: "拒绝",
      approve: "批准执行",
      blockedTitle: "策略拦截 · 破坏性指令",
      blockedDetail: "高危删除或系统关机指令已被主机策略拦截，拒绝经 MCP 自动执行。",
      approvalTitle: "等待桌面端人工审批",
      approvalDetail: "该指令会修改远端服务或文件状态，需在 Portus「实时会话与审批」中批准。",
      allowedTitle: "只读指令 · 策略放行",
      allowedDetail: "prod-api-01 已授权只读排查 · 14.2 ms · 已记录会话审计",
      rejectedTitle: "已拒绝审批请求",
      rejectedDetail: "MCP 客户端已收到拒绝回执，远端未执行任何指令。",
      approvedTitle: "已批准并执行完成",
      approvedDetail: "退出码 0 · 耗时 86 ms · 全程输出已归档至审计回放。",
    },
    jumpHost: {
      zoomOutAria: "缩小",
      zoomInAria: "放大",
      tunnels: "转发隧道",
      copied: "已复制",
      sshConfig: "SSH Config",
      svgAria: "可拖拽的多级跳板机与端口转发拓扑演示",
      draggingPrefix: "移动节点",
      draggingSuffix: "· 自动保持 ProxyJump 链路",
      hint: "拖拽节点 · 悬停高亮跳板链路",
    },
    sftpDrawer: {
      upAria: "返回上级目录",
      uploading: "四路并发上传中…",
      reupload: "重新上传",
      upload: "模拟拖拽上传",
      streamsLabel: "256 KiB × 4 并发",
      colName: "名称",
      colPerm: "权限",
      colSize: "大小",
      hintLeft: "点击文件夹进入目录 · 点击文件注入路径到终端",
      hintRight: "⌘⇧E 呼出抽屉",
      injectedTitle: "已注入当前终端光标处",
      close: "关闭",
    },
    vaultDemo: {
      vaultTab: "加密金库",
      shortcutsTab: "快捷键",
      backToScope: "返回选择",
      inspectSchema: "查看加密结构",
      tryPalette: "试按 ⌘K",
      copied: "已复制",
      copy: "复制",
      cipherLabel: "AES-GCM 加密",
      itemsLabel: "项配置已就绪",
      ramLabel: "派生内存滞留",
      scopes: [
        { id: "hosts", label: "SSH / Mosh / 串口主机", count: 6, note: "含跳板与分组" },
        { id: "keys", label: "密钥库与密码凭据", count: 4, note: "Ed25519 / RSA" },
        { id: "tunnels", label: "端口转发规则", count: 3, note: "L / R / SOCKS5" },
        { id: "snippets", label: "常用命令片段", count: 5, note: "一键注入终端" },
      ],
    },
    performance: {
      kicker: "Small & Fast",
      titleLead: "小到可以忽略，",
      titleMuted: "快到感觉不到",
      desc: "纯 Rust 静态编译 + GPUI GPU 渲染，正面对比 Electron 终端体量，并经 16 MiB 密集输出与真实 SSH A/B 实测验证。",
      chips: ["Rust + GPUI", "零 Electron", "Metal 双缓冲", "SIMD memchr3"],
      benchTitle: "16 MiB 密集输出 & 真实 SSH A/B 实测",
      benchSub:
        "Apple M2 · 120×40 网格 · 8,388,608 行输出（24 MiB PTY 流）· 对比上游 alacritty_terminal 0.26.0 中位数耗时",
      benchLink: "完整报告与复测命令",
      upstream: "上游",
      memLabel: "常驻内存",
      memBadge: `Electron 竞品约 ${PERF_STATS.competitorMemoryRange}`,
      memDetail:
        "主流 Electron 系终端与 SSH 客户端常驻动辄数百 MB，Portus 仅占其零头，多标签分屏与长会话依然轻盈。",
      sizeLabel: "安装包体积",
      sizeBadge: "竞品约 110–360 MB",
      sizeDetail:
        "无需捆绑 Chromium 或 Node，单二进制静态集成 SSH / SFTP / 端口转发 / Docker 与 MCP，体积小近两个数量级。",
      sshLabel: "真实 SSH 吞吐",
      sshBadge: "对比上游 alacritty",
      sshDetail:
        "对比上游 alacritty_terminal 0.26.0，64 KiB 块写耗时下降 49.0%，配合 SIMD 扫描与离锁排版，千万行日志流零卡顿。",
    },
    sizeRace: {
      title: "安装包体量对比",
      subtitle: "无 Electron、无 Chromium 运行时，相比主流跨平台 SSH 客户端小近两个数量级",
      replay: "重播",
      portusNote: "纯 Rust 单二进制 · 内置 SSH / SFTP / Docker / MCP",
    },
    mcp: {
      kicker: "Agent-Ready · stdio MCP",
      titleLead: "不塞臃肿 AI 面板，",
      titleMuted: "原生内置本地 MCP",
      desc: "由 Claude、Cursor、Codex 等客户端按需以 stdio 拉起，桌面端不监听任何端口，提供按主机授权、弹窗审批与会话审计回放。",
      replayHeader: "Agent 会话回放 · 桌面审批与审计",
      replay: "重播",
      calling: "Agent 调用中…",
      steps: [
        { kind: "user" as const, text: "排查一下 prod-api-01 上接口延迟飙升的原因，看下服务状态和最近错误日志。" },
        {
          kind: "tool" as const,
          name: "open_host_session",
          args: '{ "host": "prod-api-01" }',
          result: "→ 主机已授权 · 经 bastion-hk 建立受控 SSH 会话",
        },
        {
          kind: "tool" as const,
          name: "execute_command",
          args: '{ "cmd": "systemctl status portus-api && tail -n 50 /var/www/api/logs/err.log" }',
          result: "→ 桌面弹窗已人工批准 · 执行耗时 34 ms · 已记入审计",
          badge: "桌面已审批",
        },
        {
          kind: "agent" as const,
          text: "已定位原因：redis-cache 在 09:10 触发 maxclients 连接上限，导致 api-gateway 重试排队；建议调高上限并平滑重载。",
        },
      ],
      clientsAria: "MCP 客户端",
      copied: "已复制",
      copy: "复制",
      footerPrefix: "纯",
      footerSuffix: "零端口监听，新主机默认禁止授权；Portus 未运行时，需审批请求自动拒绝。",
      toolsTitle: (n: number) => `内置 ${n} 个工具`,
      toolsSubtitle: "按主机与工具粒度独立启停",
    },
    download: {
      kickerPrefix: "Download",
      title: "全平台原生运行",
      subtitleFallback: "当前显示备用发行版本，最新版本请查看",
      subtitleLive: "仅列出经官方核验的发行包，同步自",
      subtitleSuffix: "，支持直接下载或核验 SHA-256。",
      allReleases: "全部历史版本",
      unverifiedPrefix: "镜像报告可能有新版",
      unverifiedMid: "，暂无法向 GitHub 核验。",
      unverifiedAction: "前往 GitHub 确认",
      emptyState: "此版本暂无可用安装包，请前往 GitHub Releases 查看详情。",
      recommended: "当前设备推荐",
      archTabAria: "选择 macOS 芯片架构",
      downloadMac: (arch: "macos-arm64" | "macos-x86_64") =>
        `下载 ${arch === "macos-arm64" ? "Apple Silicon" : "Intel"} 安装包`,
      downloadOther: "下载安装包",
      mirrorSummary: "GitHub 下载不畅？选择第三方镜像",
      mirrorNote: "通过镜像下载后，请使用下方 SHA-256 核验完整性。",
      copyShaAria: (fileName: string) => `复制 ${fileName} 的 SHA-256`,
      copied: "已复制",
      copy: "复制",
    },
    footer: {
      tagline: "Rust + GPUI 原生终端、SSH、SFTP 与本地 MCP 工作台 · macOS / Windows / Linux",
      links: [
        { href: "#protocols", label: "多协议引擎" },
        { href: "#features", label: "核心能力" },
        { href: "#performance", label: "体积与性能" },
        { href: "#mcp", label: "MCP" },
        { href: "#download", label: "下载" },
      ],
      releases: "Releases",
      github: "GitHub",
    },
    palette: {
      dialogAria: "命令面板",
      searchAria: "搜索命令",
      placeholder: "搜索协议、核心功能、下载平台…",
      empty: (q: string) => `没有匹配「${q}」的命令`,
      groups: {
        jump: "跳转",
        feature: "核心功能",
        protocol: "协议与模块",
        download: "下载",
        appearance: "外观",
        links: "链接",
      },
      jumps: {
        top: "回到顶部",
        showcase: "产品实景截图",
        protocols: "多协议与工作区引擎",
        features: "核心能力演示",
        performance: "体积与性能实测",
        mcp: "接入本地 stdio MCP",
        download: "下载安装包",
      },
      features: {
        guard: "MCP 策略审批与命令拦截",
        topology: "多级跳板机与端口转发拓扑",
        sftp: "SFTP 文件抽屉与路径注入",
        vault: "AES-256-GCM 加密金库与快捷键",
      },
      toggleTheme: "切换深色 / 浅色模式",
      toggleLang: "Switch to English",
      githubRepo: "GitHub 仓库",
      allReleases: "全部发布版本",
      hintSelect: "选择",
      hintOpen: "打开",
      hintFoot: "和 Portus 里的 ⌘K 快速连接面板一样顺手",
    },
  },
} as const;
