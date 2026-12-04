export type PlatformId =
  | "macos-arm64"
  | "macos-x86_64"
  | "windows-x86_64"
  | "linux-x86_64";

export interface ReleaseAsset {
  id: PlatformId;
  osLabel: string;
  archLabel: string;
  badge: string;
  fileName: string;
  sizeLabel: string;
  description: string;
  buttonLabel: string;
  installNote: string;
  updateNote: string;
  url: string;
  sha256: string | null;
}

export interface LatestReleaseData {
  version: string;
  tag: string;
  releaseUrl: string;
  publishedAt: string | null;
  assets: ReleaseAsset[];
  source: "github" | "fallback";
  unverifiedTag?: string;
}

export const SITE_URL = "https://portus.fastvibe.dev";
export const GITHUB_REPO = "tyuan511/Portus";
export const REPO_URL = `https://github.com/${GITHUB_REPO}`;
export const RELEASES_URL = `${REPO_URL}/releases`;
export const RELEASES_LATEST_URL = `${RELEASES_URL}/latest`;

export const FALLBACK_VERSION = "0.3.0";
export const FALLBACK_TAG = `v${FALLBACK_VERSION}`;

export const FALLBACK_RELEASE: LatestReleaseData = {
  version: FALLBACK_VERSION,
  tag: FALLBACK_TAG,
  releaseUrl: `${REPO_URL}/releases/tag/${FALLBACK_TAG}`,
  publishedAt: "2026-12-03T12:12:24Z",
  source: "fallback",
  assets: [
    {
      id: "macos-arm64",
      osLabel: "macOS",
      archLabel: "Apple Silicon (M1 – M4)",
      badge: "ARM64 · .dmg",
      fileName: `Portus-${FALLBACK_TAG}-macos-arm64.dmg`,
      sizeLabel: "4.68 MiB",
      description: "适用 M1 / M2 / M3 / M4 系列 Mac，Metal 硬件加速",
      buttonLabel: "下载 macOS (Apple Silicon)",
      installNote: "打开磁盘映像后，将 Portus 拖入「应用程序」文件夹即可使用。",
      updateNote: "已通过 Apple Developer ID 签名与公证，支持应用内更新检查",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-macos-arm64.dmg`,
      sha256: "10d40d78b3126321b24fdfcb10308e4503ff4f4c4269fa755f7d4ac4c777d9ed",
    },
    {
      id: "macos-x86_64",
      osLabel: "macOS",
      archLabel: "Intel 处理器",
      badge: "x86_64 · .dmg",
      fileName: `Portus-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sizeLabel: "5.24 MiB",
      description: "适用 Intel 处理器 Mac，原生 DMG 镜像包",
      buttonLabel: "下载 macOS (Intel)",
      installNote: "打开磁盘映像后，将 Portus 拖入「应用程序」文件夹即可使用。",
      updateNote: "已通过 Apple Developer ID 签名与公证，支持应用内更新检查",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sha256: "60c7c561859973e88f338df3f09be5f7ff3d7dcf17d90159ba8388ceb6219727",
    },
    {
      id: "windows-x86_64",
      osLabel: "Windows",
      archLabel: "Windows 10 / 11 (64 位)",
      badge: "x86_64 · .zip",
      fileName: `Portus-${FALLBACK_TAG}-windows-x86_64.zip`,
      sizeLabel: "5.84 MiB",
      description: "解压后运行 Portus.exe，本地终端默认使用 ConPTY",
      buttonLabel: "下载 Windows (x64)",
      installNote: "解压压缩包后直接运行 Portus.exe，本地终端默认使用原生 ConPTY。",
      updateNote: "发现新版时自动引导前往发布页下载",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-windows-x86_64.zip`,
      sha256: "3349c9116e22b4d3387f8944da4544e27e2ae9907e361a4b99300ea2168daebb",
    },
    {
      id: "linux-x86_64",
      osLabel: "Linux",
      archLabel: "Wayland / X11 (64 位)",
      badge: "x86_64 · .tar.gz",
      fileName: `Portus-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sizeLabel: "10.45 MiB",
      description: "含 .desktop 文件与图标，支持 Wayland / X11 + Vulkan / OpenGL",
      buttonLabel: "下载 Linux (x64)",
      installNote: "解压归档后运行 Portus 二进制文件，内含 .desktop 桌面快捷方式与图标。",
      updateNote: "发现新版时自动引导前往发布页下载",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sha256: "e0ad84f273761dbb13bdcf9d9bbac6a2387793fdae0e607c5f546d46912fa2bf",
    },
  ],
};

/** Headline macOS ARM64 size in MiB, parsed from live release metadata. */
export function getHeadlineSizeMiB(release: LatestReleaseData): number {
  const arm = release.assets.find((a) => a.id === "macos-arm64") ?? release.assets[0];
  const parsed = Number.parseFloat((arm?.sizeLabel ?? "").replace(/[^\d.]/g, ""));
  return Number.isFinite(parsed) && parsed > 0 ? parsed : 4.68;
}

/* ---------- Product Tour Showcase ---------- */

export interface ShowcaseHotspot {
  x: number;
  y: number;
  label: string;
}

export interface ShowcaseTab {
  id: string;
  shortLabel: string;
  label: string;
  imageDark: string;
  imageLight: string;
  alt: string;
  caption: string;
  hotspots: ShowcaseHotspot[];
}

export const SHOWCASE_TABS: ShowcaseTab[] = [
  {
    id: "terminal",
    shortLabel: "终端工作区",
    label: "GPU 加速终端与多标签工作区",
    imageDark: "/images/screenshots/terminal-dark.png",
    imageLight: "/images/screenshots/terminal-light.png",
    alt: "Portus 原生 GPUI 终端工作区截图，使用 JetBrains Mono 连字渲染服务状态、Docker 容器、Git 图谱与访问日志",
    caption:
      "基于 GPUI 与补丁版 alacritty_terminal 网格引擎，原生渲染 JetBrains Mono 连字、256 色状态条、多标签会话、分屏、SFTP 文件抽屉与命令片段。",
    hotspots: [
      { x: 24, y: 2.5, label: "多标签会话栏 · 本地 PTY 与 SSH 会话自由切换" },
      { x: 91, y: 2.5, label: "⌘K 快速连接 · 输入 user@host:port 或检索主机" },
      { x: 35, y: 40, label: "GPU 加速终端网格 · 支持连字、中文 IME 与 ⌘F 搜索" },
      { x: 89, y: 97.6, label: "底部快捷抽屉 · 一键切换分屏 / 文件抽屉 / 命令片段" },
    ],
  },
  {
    id: "hosts",
    shortLabel: "多协议主机",
    label: "多协议主机与资产管理工作台",
    imageDark: "/images/screenshots/hosts-dark.png",
    imageLight: "/images/screenshots/hosts-light.png",
    alt: "Portus 原生主机管理工作台截图，按分组展示 SSH、Mosh、Telnet 与 Serial 串口主机卡片",
    caption:
      "按 Edge & Hardware、Production、Staging & Kubernetes 等分组集中管理主机、密钥库、端口转发与命令片段，支持一键导入 ~/.ssh/config 与按协议筛选。",
    hotspots: [
      { x: 8.5, y: 22, label: "资产导航栏 · 主机 / 密钥库 / 端口转发 / 命令片段统一托管" },
      { x: 31, y: 15.6, label: "按 SSH / Mosh / Telnet / Serial 协议一键筛选" },
      { x: 84, y: 8.2, label: "一键导入 ~/.ssh/config 与卡片/列表双视图切换" },
      { x: 52, y: 49, label: "主机分组卡片 · 展示协议徽章、自定义图标与标签" },
    ],
  },
  {
    id: "themes",
    shortLabel: "主题与外观",
    label: "20 套内置主题配色与毛玻璃窗口",
    imageDark: "/images/screenshots/settings-dark.png",
    imageLight: "/images/screenshots/settings-light.png",
    alt: "Portus 原生设置界面截图，展示 10 套深色与 10 套浅色内置终端主题配色及窗口透明度调节",
    caption:
      "内置 10 套深色与 10 套浅色精选主题（石墨、纸白、午夜、北欧、德古拉、One Dark、Gruvbox、Rosé Pine 等），支持 50%–100% 原生毛玻璃不透明度与中英双语切换。",
    hotspots: [
      { x: 25, y: 28, label: "侧边设置导航 · 外观 / 终端 / 连接 / MCP 服务 / 云同步 / 加密备份" },
      { x: 84, y: 22.5, label: "深色 (10) / 浅色 (10) 主题分组即时预览切换" },
      { x: 63, y: 39, label: "20 套内置精选配色 · 一键同步全局界面与终端调色板" },
      { x: 63, y: 69, label: "窗口不透明度滑块 · 低于 100% 自动启用 macOS 原生高斯模糊" },
    ],
  },
];

/* ---------- Protocols & Built-in Engines Constellation ---------- */

export type ProtocolCategory = "全部" | "远程协议" | "传输与容器" | "本地与扩展";

export const PROTOCOL_CATEGORIES: Exclude<ProtocolCategory, "全部">[] = [
  "远程协议",
  "传输与容器",
  "本地与扩展",
];

export interface ProtocolEngine {
  id: string;
  name: string;
  short: string;
  category: Exclude<ProtocolCategory, "全部">;
  badge: string;
  protocols: string[];
  capabilities: string[];
}

export const PROTOCOLS: ProtocolEngine[] = [
  {
    id: "ssh",
    name: "SSH (russh)",
    short: "SSH",
    category: "远程协议",
    badge: "纯 Rust 异步引擎",
    protocols: ["SSHv2", "ProxyJump", "Ed25519"],
    capabilities: [
      "纯 Rust 异步 russh 实现，零外部 OpenSSH 子进程开销",
      "支持多级跳板机（Jump Host）链路与密钥库密码复用",
      "一键导入 ~/.ssh/config，⌘K 支持 user@host:port 快速直连",
      "实时显示往返延迟、远端 CPU / 内存 / 磁盘状态条",
    ],
  },
  {
    id: "mosh",
    name: "Mosh 漫游终端",
    short: "Mosh",
    category: "远程协议",
    badge: "弱网抗丢包",
    protocols: ["UDP", "Roaming", "Local Echo"],
    capabilities: [
      "基于本地可执行 mosh 协同运行，高丢包网络依然跟手",
      "Wi-Fi / 蜂窝网络切换或电脑休眠唤醒后保持会话不断连",
      "支持本地预测回显，跨洲际高延迟链路输入零卡顿",
      "与主机分组、标签与快捷连接面板无缝统一管理",
    ],
  },
  {
    id: "telnet",
    name: "Telnet 协议",
    short: "Telnet",
    category: "远程协议",
    badge: "网络设备兼容",
    protocols: ["TCP", "NVT", "Legacy"],
    capabilities: [
      "面向传统交换机、路由器与老旧工业设备管理口",
      "完整处理 Telnet 选项协商与窗口尺寸同步",
      "与 SSH 主机共享分组、标签与终端分屏工作区",
      "支持命令片段库一键下发常用巡检与诊断指令",
    ],
  },
  {
    id: "serial",
    name: "Serial 串口调试",
    short: "Serial",
    category: "远程协议",
    badge: "硬件 / 嵌入式",
    protocols: ["RS-232", "USB-TTL", "115200"],
    capabilities: [
      "自动枚举本机 /dev/cu.*、/dev/ttyUSB* 与 COM 串口设备",
      "可灵活配置波特率、数据位、停止位、校验位与流控",
      "直连机架交换机 Console、路由器与嵌入式开发板",
      "完整复用 GPU 加速终端渲染与中文输出检索能力",
    ],
  },
  {
    id: "sftp",
    name: "SFTP 文件抽屉",
    short: "SFTP",
    category: "传输与容器",
    badge: "256 KiB 四路并发",
    protocols: ["SFTP v3", "Drag & Drop"],
    capabilities: [
      "终端右侧 ⌘⇧E 一键呼出，不离开命令行即可浏览远端目录",
      "256 KiB 四路并发分片传输，大文件上传下载稳定高速",
      "支持本地文件拖拽直接上传，点击远端文件将路径注入终端",
      "与当前 SSH 会话复用同一加密通道，无需二次认证",
    ],
  },
  {
    id: "docker",
    name: "Docker 实时日志",
    short: "Docker",
    category: "传输与容器",
    badge: "虚拟化日志流",
    protocols: ["Containers", "Live Tail"],
    capabilities: [
      "在活跃 SSH 工作区右侧直接查看远端宿主机容器列表",
      "虚拟化渲染实时日志流，万行滚动依然保持低内存占用",
      "一键检视容器运行状态、端口映射与异常退出信息",
      "配合终端分屏边看日志边执行热更新与服务排障",
    ],
  },
  {
    id: "tunnels",
    name: "端口转发隧道",
    short: "端口转发",
    category: "传输与容器",
    badge: "L / R / SOCKS5",
    protocols: ["Local -L", "Remote -R", "SOCKS5 -D"],
    capabilities: [
      "可视化统一管理 Local 本地转发与 Remote 远程转发规则",
      "内置 SOCKS5 动态代理隧道，安全访问内网 Web 与数据库",
      "隧道规则随 AES-256-GCM 加密金库统一备份与迁移",
      "底部状态栏实时呈现活跃隧道数量并支持快速启停",
    ],
  },
  {
    id: "local-mcp",
    name: "Local PTY & MCP",
    short: "PTY / MCP",
    category: "本地与扩展",
    badge: "GPU 终端 + AI 通道",
    protocols: ["PTY / ConPTY", "stdio MCP"],
    capabilities: [
      "macOS / Linux 本地 PTY 与 Windows 原生 ConPTY 多标签分屏",
      "补丁版 alacritty_terminal + CoreText 离锁排版，支持中文 IME",
      "本地 stdio MCP 服务零端口暴露，按主机粒度默认拒绝授权",
      "桌面端弹窗审批敏感指令，完整记录审计日志与会话回放",
    ],
  },
];

/* ---------- Seamless Compatibility Strip ---------- */

export interface CompatItem {
  name: string;
  note: string;
}

export const COMPAT_ITEMS: CompatItem[] = [
  { name: "~/.ssh/config", note: "一键解析并导入现有 SSH 配置与跳板机" },
  { name: "Ed25519 / RSA 密钥", note: "密钥库集中托管与跨主机复用" },
  { name: ".portus-vault", note: "Argon2id + AES-256-GCM 加密迁移包" },
  { name: ".bulwark-vault", note: "无缝兼容旧版 Bulwark 加密备份导入" },
  { name: "zsh / bash / ConPTY", note: "三端原生本地 Shell 支持" },
  { name: "Claude / Cursor / Codex", note: "标准 stdio MCP 一键接入" },
];

/* ---------- MCP Tools & Multi-Client Configs ---------- */

export interface McpTool {
  name: string;
  desc: string;
  highlight?: boolean;
}

export const MCP_TOOLS: McpTool[] = [
  { name: "list_hosts", desc: "读取已授权开放给 AI 的主机列表" },
  { name: "list_snippets", desc: "查询预设运维与排障命令片段" },
  { name: "open_host_session", desc: "按主机授权策略建立受控远端 SSH 会话", highlight: true },
  { name: "close_host_session", desc: "主动释放并关闭指定远端会话" },
  { name: "execute_command", desc: "经权限校验与桌面人工审批后执行命令", highlight: true },
  { name: "run_snippet", desc: "经审批后在远端会话执行已验证命令片段" },
  { name: "sftp_list", desc: "列出受控远端目录结构与文件属性" },
  { name: "sftp_read", desc: "只读获取远端配置或日志文件内容" },
  { name: "sftp_write", desc: "经审批后向远端受控路径写入文件", highlight: true },
  { name: "list_terminal_sessions", desc: "查看当前桌面端活跃终端会话" },
  { name: "open_split_pane", desc: "联动桌面应用打开分屏展示诊断视图" },
  { name: "notify_session", desc: "向桌面应用推送任务进展与告警通知" },
  { name: "set_session_status", desc: "更新桌面端会话状态标记" },
];

export type McpOs = "macos" | "windows" | "linux";
export type McpClientFormat = "json" | "toml" | "shell" | "zed";

export interface McpClient {
  id: string;
  label: string;
  format: McpClientFormat;
  path: Record<McpOs, string>;
}

export const MCP_CLIENTS: McpClient[] = [
  {
    id: "claude-desktop",
    label: "Claude Desktop",
    format: "json",
    path: {
      macos: "~/Library/Application Support/Claude/claude_desktop_config.json",
      windows: "%APPDATA%\\Claude\\claude_desktop_config.json",
      linux: "~/.config/Claude/claude_desktop_config.json",
    },
  },
  {
    id: "cursor",
    label: "Cursor",
    format: "json",
    path: {
      macos: "~/.cursor/mcp.json",
      windows: "%USERPROFILE%\\.cursor\\mcp.json",
      linux: "~/.cursor/mcp.json",
    },
  },
  {
    id: "codex",
    label: "Codex",
    format: "toml",
    path: {
      macos: "~/.codex/config.toml",
      windows: "%USERPROFILE%\\.codex\\config.toml",
      linux: "~/.codex/config.toml",
    },
  },
  {
    id: "claude-code",
    label: "Claude Code",
    format: "shell",
    path: {
      macos: "终端执行一次即可",
      windows: "PowerShell 执行一次即可",
      linux: "终端执行一次即可",
    },
  },
  {
    id: "windsurf",
    label: "Windsurf",
    format: "json",
    path: {
      macos: "~/.codeium/windsurf/mcp_config.json",
      windows: "%USERPROFILE%\\.codeium\\windsurf\\mcp_config.json",
      linux: "~/.codeium/windsurf/mcp_config.json",
    },
  },
  {
    id: "zed",
    label: "Zed",
    format: "zed",
    path: {
      macos: "~/.config/zed/settings.json",
      windows: "%APPDATA%\\Zed\\settings.json",
      linux: "~/.config/zed/settings.json",
    },
  },
];

export const MCP_BINARY_PATH: Record<McpOs, string> = {
  macos: "/Applications/Portus.app/Contents/MacOS/Portus",
  windows: "C:\\path\\to\\Portus.exe",
  linux: "/path/to/Portus",
};

export const MCP_ARGS = ["--mcp-stdio"];

export function buildMcpConfig(client: McpClient, os: McpOs): string {
  const bin = MCP_BINARY_PATH[os];
  const jsonBin = JSON.stringify(bin).slice(1, -1);
  const jsonArgs = MCP_ARGS.map((a) => JSON.stringify(a)).join(", ");
  switch (client.format) {
    case "json":
      return `{
  "mcpServers": {
    "portus": {
      "command": "${jsonBin}",
      "args": [${jsonArgs}]
    }
  }
}`;
    case "zed":
      return `{
  "context_servers": {
    "portus": {
      "command": "${jsonBin}",
      "args": [${jsonArgs}]
    }
  }
}`;
    case "toml":
      return `[mcp_servers.portus]
command = "${jsonBin}"
args = [${MCP_ARGS.map((a) => `"${a}"`).join(", ")}]`;
    case "shell":
      return `claude mcp add portus -- ${bin} ${MCP_ARGS.join(" ")}`;
    default:
      return "";
  }
}

/* ---------- Performance, Size Race & PTY Benchmarks ---------- */

export interface SizeComparison {
  label: string;
  note: string;
  rangeMb: [number, number] | null;
}

export const SIZE_COMPARISONS: SizeComparison[] = [
  { label: "Portus", note: "纯 Rust 单二进制 · 内置 SSH / SFTP / Docker / MCP", rangeMb: null },
  { label: "主流 Electron 系 SSH 终端", note: "Tabby / Electerm 等，捆绑 Chromium + Node 运行时", rangeMb: [110, 240] },
  { label: "重型商业跨平台 SSH 客户端", note: "Termius / 套件类，捆绑多运行时与云同步组件", rangeMb: [160, 360] },
];

export const PERF_STATS = {
  memoryResidentMb: 43.7,
  memoryPeakMb: 62.8,
  competitorMemoryRange: "250–600 MB",
  sshThroughputGainPct: 49.0,
};

export const BENCHMARKS = [
  {
    title: "3 B 小块高频 Grid::feed",
    baselineLabel: "上游 alacritty_terminal 1071.3 ms",
    portusLabel: "Portus 621.1 ms",
    gain: "耗时下降 42.0%",
    portusPercent: 58,
  },
  {
    title: "96 B 常规行输出 Grid::feed",
    baselineLabel: "上游 alacritty_terminal 660.2 ms",
    portusLabel: "Portus 367.3 ms",
    gain: "耗时下降 44.4%",
    portusPercent: 55.6,
  },
  {
    title: "真实 SSH 直连 64 KiB 块写",
    baselineLabel: "上游 1.208 s",
    portusLabel: "Portus 0.616 s",
    gain: "耗时下降 49.0%",
    portusPercent: 51,
  },
];

export const SHORTCUTS = [
  { label: "新建本地终端标签", keys: "⌘T" },
  { label: "打开快速连接（支持 user@host:port）", keys: "⌘K" },
  { label: "当前工作区分屏", keys: "⌘D" },
  { label: "搜索终端内容", keys: "⌘F" },
  { label: "显示或隐藏 SFTP 文件抽屉", keys: "⌘⇧E" },
  { label: "打开设置（MCP 服务 / 加密金库）", keys: "⌘," },
];

export const SOURCE_COMMANDS: Record<
  "macos" | "linux" | "windows",
  { label: string; note: string; cmd: string }
> = {
  macos: {
    label: "macOS",
    note: "需要 Rust 1.98+ 与 Xcode Metal 工具链",
    cmd: `git clone https://github.com/tyuan511/Portus.git
cd Portus
# 若构建提示缺少 Metal 工具链，先执行：
# xcodebuild -downloadComponent metalToolchain
cargo run --locked`,
  },
  linux: {
    label: "Linux (Ubuntu/Debian)",
    note: "需要 Rust 1.98+、Wayland/X11 与 Vulkan/OpenGL 驱动",
    cmd: `sudo apt install libwayland-dev libxkbcommon-dev libxkbcommon-x11-dev \\
  libfontconfig1-dev libudev-dev clang libclang-dev cmake
git clone https://github.com/tyuan511/Portus.git
cd Portus
cargo run --locked`,
  },
  windows: {
    label: "Windows",
    note: "需要 Rust 1.98+ 与 Visual Studio Build Tools (MSVC)",
    cmd: `git clone https://github.com/tyuan511/Portus.git
cd Portus
cargo run --locked`,
  },
};

export const BANDWIDTH_OPTIONS_MBPS = [10, 50, 100, 500];

export function estimateDownloadSeconds(mebibytes: number, mbps: number): number {
  if (mbps <= 0) return Number.POSITIVE_INFINITY;
  return (mebibytes * 1024 * 1024 * 8) / (mbps * 1_000_000);
}

export function formatDuration(seconds: number): string {
  if (!Number.isFinite(seconds)) return "—";
  if (seconds < 1) return "< 1 s";
  if (seconds < 10) return `${seconds.toFixed(1)} s`;
  if (seconds < 60) return `${Math.round(seconds)} s`;
  const m = Math.floor(seconds / 60);
  const s = Math.round(seconds % 60);
  return s === 0 ? `${m} min` : `${m} min ${s} s`;
}
