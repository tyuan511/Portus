export type PlatformId =
  | "macos-arm64"
  | "macos-x86_64"
  | "windows-x86_64"
  | "linux-x86_64";

export interface ReleaseAsset {
  id: PlatformId;
  osLabel: string;
  archLabel: string;
  fileName: string;
  sizeLabel: string;
  description: string;
  buttonLabel: string;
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
}

export const GITHUB_REPO = "tyuan511/Portus";
export const REPO_URL = `https://github.com/${GITHUB_REPO}`;
export const RELEASES_URL = `${REPO_URL}/releases`;

export const FALLBACK_VERSION = "0.2.2";
export const FALLBACK_TAG = `v${FALLBACK_VERSION}`;

export const FALLBACK_RELEASE: LatestReleaseData = {
  version: FALLBACK_VERSION,
  tag: FALLBACK_TAG,
  releaseUrl: `${REPO_URL}/releases/tag/${FALLBACK_TAG}`,
  publishedAt: "2026-12-03T11:07:58Z",
  source: "fallback",
  assets: [
    {
      id: "macos-arm64",
      osLabel: "macOS · Apple Silicon",
      archLabel: "arm64",
      fileName: `Portus-${FALLBACK_TAG}-macos-arm64.dmg`,
      sizeLabel: "4.68 MiB",
      description: "适用 M1 / M2 / M3 / M4 系列 Mac，Metal 硬件加速",
      buttonLabel: "下载 macOS (Apple Silicon)",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-macos-arm64.dmg`,
      sha256: "00017c593b1ac4e8247160bdc5ac08db073aee41969854249daf26d8240d46b8",
    },
    {
      id: "macos-x86_64",
      osLabel: "macOS · Intel",
      archLabel: "x86_64",
      fileName: `Portus-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sizeLabel: "5.23 MiB",
      description: "适用 Intel 处理器 Mac，原生 DMG 镜像包",
      buttonLabel: "下载 macOS (Intel)",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-macos-x86_64.dmg`,
      sha256: "d3d7a1c0b67e9347f64492249ec57dc1b0e38e57beb2c49120260db228b0cf37",
    },
    {
      id: "windows-x86_64",
      osLabel: "Windows x64",
      archLabel: "x86_64",
      fileName: `Portus-${FALLBACK_TAG}-windows-x86_64.zip`,
      sizeLabel: "5.82 MiB",
      description: "解压后运行 Portus.exe，本地终端默认使用 ConPTY",
      buttonLabel: "下载 Windows x64",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-windows-x86_64.zip`,
      sha256: "840e270ce07bb15ad6978b90120df42b60b6047b1e8a6ea7845ca14d9ab3434e",
    },
    {
      id: "linux-x86_64",
      osLabel: "Linux x64",
      archLabel: "x86_64",
      fileName: `Portus-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sizeLabel: "10.43 MiB",
      description: "含 .desktop 文件与图标，支持 Wayland / X11 + Vulkan / OpenGL",
      buttonLabel: "下载 Linux x64",
      url: `${REPO_URL}/releases/download/${FALLBACK_TAG}/Portus-${FALLBACK_TAG}-linux-x86_64.tar.gz`,
      sha256: "50c9c655a582d6ee4f524972c4cc10c9d6a2fb388a21cacc1675b338a96e8458",
    },
  ],
};

export interface FeatureItem {
  id: string;
  title: string;
  description: string;
  tags: string[];
  accent: "blue" | "cyan" | "green" | "amber" | "indigo" | "violet";
  highlight?: boolean;
}

export const FEATURES: FeatureItem[] = [
  {
    id: "terminal",
    title: "GPU 加速终端工作区",
    description:
      "基于 GPUI 与优化版 alacritty_terminal 网格引擎，支持本地 PTY（zsh / bash / ConPTY）、标签页拖拽与右键菜单、任意方向分屏、内容搜索与完整中文 IME 输入。",
    tags: ["多标签 & 分屏", "中文输入法", "终端搜索"],
    accent: "blue",
  },
  {
    id: "hosts",
    title: "多协议主机与跳板机管理",
    description:
      "内置异步 russh 引擎，支持多级跳板机（Jump Host）、一键导入 ~/.ssh/config、密钥库密码复用与快速连接（⌘K），并原生支持 Mosh、Telnet 与串口调试。",
    tags: ["SSH / 多跳代理", "Mosh / Telnet", "Serial 串口"],
    accent: "cyan",
  },
  {
    id: "sftp",
    title: "SFTP 文件抽屉 & Docker 日志",
    description:
      "终端右侧一键呼出 SFTP 文件抽屉（⌘⇧E），直接浏览远端目录、拖拽上传下载或插入路径；工作区同时支持查看远端 Docker 容器与实时日志流。",
    tags: ["SFTP 双向传输", "路径注入终端", "Docker 实时日志"],
    accent: "green",
  },
  {
    id: "tunnels",
    title: "端口转发与命令片段库",
    description:
      "统一管理本地转发、远程转发与 SOCKS5 动态代理隧道；将常用排障与部署脚本保存在片段库中，随时一键发送到当前活跃终端。",
    tags: ["Local / Remote", "SOCKS5 动态隧道", "命令片段注入"],
    accent: "amber",
  },
  {
    id: "vault",
    title: "AES-256-GCM 加密金库",
    description:
      "使用 Argon2 密钥派生与 AES-256-GCM 加密导出 .portus-vault 备份文件，完整保护主机配置、密钥库、端口转发规则与命令片段，兼容旧版 .bulwark-vault 导入。",
    tags: ["AES-256-GCM", "Argon2 派生", "加密迁移备份"],
    accent: "indigo",
  },
  {
    id: "mcp",
    title: "本地 stdio MCP 与桌面审批",
    description:
      "面向 AI 编程助手设计的受控运维通道。由客户端按需执行 Portus --mcp-stdio，桌面端不监听任何端口，支持按主机粒度授权、弹窗审批与会话审计回放。",
    tags: ["stdio 零端口", "默认拒绝策略", "实时审批 & 审计"],
    accent: "violet",
    highlight: true,
  },
];

export const MCP_TOOLS = [
  {
    name: "list_hosts / list_snippets",
    desc: "读取已授权主机列表与预设命令片段",
  },
  {
    name: "open_host_session / close_host_session",
    desc: "按主机策略建立或关闭远端 SSH 会话",
  },
  {
    name: "execute_command / run_snippet",
    desc: "经权限校验与人工审批后执行命令或片段",
  },
  {
    name: "sftp_list / sftp_read / sftp_write",
    desc: "列出远端目录并读写受控路径文件",
  },
  {
    name: "list_terminal_sessions / open_split_pane",
    desc: "查看当前桌面端终端会话并联动打开分屏",
  },
  {
    name: "notify_session / set_session_status",
    desc: "向桌面应用发送会话状态变更与任务通知",
  },
];

export const MCP_CONFIG_SNIPPET = `{
  "mcpServers": {
    "portus": {
      "command": "/Applications/Portus.app/Contents/MacOS/Portus",
      "args": ["--mcp-stdio"]
    }
  }
}`;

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
