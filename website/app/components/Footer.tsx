"use client";

import Image from "next/image";
import { Command } from "lucide-react";
import { RELEASES_LATEST_URL, REPO_URL } from "../data/portus";

export function Footer({ tag }: { tag: string }) {
  return (
    <footer className="bg-[#fafafa] py-10 dark:bg-[#07090e]">
      <div className="mx-auto flex max-w-6xl flex-col items-start justify-between gap-6 px-4 sm:flex-row sm:items-center sm:px-6 lg:px-8">
        <div className="flex items-center gap-3">
          <Image
            src="/images/logo.png"
            alt="Portus"
            width={28}
            height={28}
            className="h-7 w-7 rounded-lg"
          />
          <div>
            <div className="text-sm font-semibold text-zinc-950 dark:text-white">
              Portus {tag}
            </div>
            <div className="text-xs text-zinc-500 dark:text-zinc-400">
              Rust + GPUI 原生终端、SSH、SFTP 与本地 MCP 工作台 · macOS / Windows / Linux
            </div>
          </div>
        </div>

        <div className="flex flex-wrap items-center gap-5 text-xs font-medium text-zinc-500 dark:text-zinc-400">
          <a href="#protocols" className="transition hover:text-zinc-950 dark:hover:text-white">
            多协议引擎
          </a>
          <a href="#features" className="transition hover:text-zinc-950 dark:hover:text-white">
            核心能力
          </a>
          <a href="#performance" className="transition hover:text-zinc-950 dark:hover:text-white">
            体积与性能
          </a>
          <a href="#mcp" className="transition hover:text-zinc-950 dark:hover:text-white">
            MCP
          </a>
          <a href="#download" className="transition hover:text-zinc-950 dark:hover:text-white">
            下载
          </a>
          <a
            href={RELEASES_LATEST_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-zinc-950 dark:hover:text-white"
          >
            Releases
          </a>
          <a
            href={REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-zinc-950 dark:hover:text-white"
          >
            GitHub
          </a>
          <button
            type="button"
            onClick={() => window.dispatchEvent(new CustomEvent("portus:open-palette"))}
            className="inline-flex items-center gap-1 rounded-md border border-zinc-900/10 px-2 py-1 font-medium text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:border-white/10 dark:text-zinc-300 dark:hover:bg-white/[0.06] dark:hover:text-white"
          >
            <Command className="h-3 w-3" />K
          </button>
        </div>
      </div>
    </footer>
  );
}
