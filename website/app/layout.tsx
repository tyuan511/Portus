import type { Metadata } from "next";
import Script from "next/script";
import { Geist, JetBrains_Mono } from "next/font/google";
import { SITE_URL } from "./data/portus";
import "./globals.css";

const geistSans = Geist({
  variable: "--font-geist-sans",
  subsets: ["latin"],
});

const jetbrainsMono = JetBrains_Mono({
  variable: "--font-jetbrains-mono",
  subsets: ["latin"],
});

export const metadata: Metadata = {
  metadataBase: new URL(SITE_URL),
  title: "Portus — 为 macOS、Windows 和 Linux 打造的纯 Rust 原生终端与 SSH 工作台",
  description:
    "基于 Rust 与 GPUI 构建的跨平台原生终端工作台：内置 SSH / Mosh / Telnet / 串口、SFTP 文件抽屉、Docker 实时日志、端口转发与本地 stdio MCP 服务。安装包约 4 MB、常驻内存 43.7 MB，告别 Electron。",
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
    canonical: "/",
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
    url: SITE_URL,
    siteName: "Portus",
    locale: "zh_CN",
    title: "Portus — 纯 Rust + GPUI 原生终端、SSH、SFTP 与 MCP 工作台",
    description:
      "GPU 加速跨平台原生终端与 SSH 工作台：内置 SFTP 文件抽屉、端口转发、Mosh / Telnet / 串口与本地 stdio MCP 服务。安装包约 4 MB，支持 macOS、Windows 与 Linux。",
  },
  twitter: {
    card: "summary_large_image",
    title: "Portus — Native Rust & GPUI Terminal, SSH, SFTP & MCP Client",
    description:
      "GPU-accelerated native terminal & SSH workbench in Rust + GPUI with SFTP, port forwarding, Mosh/Serial, and built-in MCP server for macOS, Windows & Linux.",
  },
};

const THEME_INIT_SCRIPT = `(function(){try{var q=new URLSearchParams(location.search).get('theme');var t=q==='dark'||q==='light'?q:localStorage.getItem('portus-theme');var d=t==='dark'||(t!=='light'&&window.matchMedia('(prefers-color-scheme: dark)').matches);document.documentElement.classList.toggle('dark',d);}catch(e){}})();`;

export default function RootLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return (
    <html
      lang="zh-CN"
      suppressHydrationWarning
      className={`${geistSans.variable} ${jetbrainsMono.variable} antialiased`}
    >
      <body className="min-h-full flex flex-col bg-[#fafafa] text-zinc-950 selection:bg-sky-500/20 selection:text-sky-950 dark:bg-[#07090e] dark:text-zinc-100 dark:selection:text-sky-200">
        <Script id="portus-theme-init" strategy="beforeInteractive">
          {THEME_INIT_SCRIPT}
        </Script>
        {children}
      </body>
    </html>
  );
}
