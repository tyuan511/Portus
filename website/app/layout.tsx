import type { Metadata } from "next";
import "./globals.css";

export const metadata: Metadata = {
  title: "Portus — Rust & GPUI 原生终端、SSH、SFTP 与本地 MCP 工作台",
  description:
    "基于 Rust 与 GPUI 构建的跨平台原生终端工作台，集成多标签分屏终端、SSH / Mosh / Telnet / 串口、SFTP 文件抽屉、Docker 实时日志、端口转发与本地 stdio MCP 服务。",
};

const THEME_INIT_SCRIPT = `(() => {
  try {
    const saved = localStorage.getItem('portus-theme');
    const prefersLight = window.matchMedia('(prefers-color-scheme: light)').matches;
    const theme = saved === 'light' || saved === 'dark' ? saved : (prefersLight ? 'light' : 'dark');
    const root = document.documentElement;
    root.classList.toggle('dark', theme === 'dark');
    root.dataset.theme = theme;
  } catch {
    document.documentElement.classList.add('dark');
  }
})();`;

export default function RootLayout({ children }: LayoutProps<"/">) {
  return (
    <html lang="zh-CN" className="dark h-full antialiased" suppressHydrationWarning>
      <head>
        <script dangerouslySetInnerHTML={{ __html: THEME_INIT_SCRIPT }} />
      </head>
      <body className="min-h-full flex flex-col bg-[#f5f7fb] text-slate-900 dark:bg-[#090b10] dark:text-white">
        {children}
      </body>
    </html>
  );
}
