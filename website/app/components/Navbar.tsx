"use client";

import { useState } from "react";
import Image from "next/image";
import { Menu, X } from "lucide-react";
import { REPO_URL } from "../data/portus";
import { ThemeToggle } from "./ThemeToggle";

const NAV_ITEMS = [
  { href: "#features", label: "功能特性" },
  { href: "#showcase", label: "产品界面" },
  { href: "#mcp", label: "MCP 接入" },
  { href: "#benchmark", label: "性能基准" },
  { href: "#download", label: "下载地址" },
];

export function Navbar({ tag }: { tag: string }) {
  const [mobileOpen, setMobileOpen] = useState(false);

  return (
    <header className="sticky top-0 z-50 border-b border-slate-900/10 bg-[#f5f7fb]/80 backdrop-blur-xl dark:border-white/10 dark:bg-[#090b10]/75">
      <div className="mx-auto flex h-16 max-w-6xl items-center justify-between px-4 sm:px-6">
        <a href="#top" className="flex items-center gap-2.5">
          <Image
            src="/images/logo.png"
            alt="Portus 图标"
            width={30}
            height={30}
            className="rounded-lg shadow-sm"
            priority
          />
          <span className="text-[17px] font-semibold tracking-tight text-slate-900 dark:text-white">
            Portus
          </span>
          <span className="rounded-full border border-sky-500/30 bg-sky-500/10 px-2 py-0.5 font-mono text-[11px] font-medium text-sky-700 dark:border-sky-400/30 dark:text-sky-300">
            {tag}
          </span>
        </a>

        <nav className="hidden items-center gap-7 md:flex" aria-label="主导航">
          {NAV_ITEMS.map((item) => (
            <a
              key={item.href}
              href={item.href}
              className="text-sm text-slate-600 transition-colors hover:text-slate-950 dark:text-white/65 dark:hover:text-white"
            >
              {item.label}
            </a>
          ))}
        </nav>

        <div className="hidden items-center gap-2.5 md:flex">
          <ThemeToggle />
          <a
            href={REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="inline-flex items-center gap-2 rounded-lg border border-slate-900/12 bg-slate-900/[0.04] px-3.5 py-1.5 text-sm font-medium text-slate-700 transition hover:border-slate-900/20 hover:bg-slate-900/[0.08] hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-white/85 dark:hover:border-white/25 dark:hover:bg-white/[0.08] dark:hover:text-white"
          >
            <svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true">
              <path d="M12 2C6.477 2 2 6.484 2 12.017c0 4.425 2.865 8.18 6.839 9.504.5.092.682-.217.682-.483 0-.237-.008-.868-.013-1.703-2.782.605-3.369-1.343-3.369-1.343-.454-1.158-1.11-1.466-1.11-1.466-.908-.62.069-.608.069-.608 1.003.07 1.53 1.032 1.53 1.032.892 1.53 2.341 1.088 2.91.832.092-.647.35-1.088.636-1.338-2.22-.253-4.555-1.113-4.555-4.951 0-1.093.39-1.988 1.029-2.688-.103-.253-.446-1.272.098-2.65 0 0 .84-.27 2.75 1.026A9.564 9.564 0 0112 6.844c.85.004 1.705.115 2.504.337 1.909-1.296 2.747-1.027 2.747-1.027.546 1.379.202 2.398.1 2.651.64.7 1.028 1.595 1.028 2.688 0 3.848-2.339 4.695-4.566 4.943.359.309.678.92.678 1.855 0 1.338-.012 2.419-.012 2.747 0 .268.18.58.688.482A10.019 10.019 0 0022 12.017C22 6.484 17.522 2 12 2z" />
            </svg>
            <span>GitHub</span>
          </a>
          <a
            href="#download"
            className="inline-flex items-center rounded-lg bg-[#007aff] px-4 py-1.5 text-sm font-medium text-white shadow-[0_6px_20px_rgba(10,132,255,0.28)] transition hover:bg-[#0066d6] dark:bg-[#0a84ff] dark:shadow-[0_6px_20px_rgba(10,132,255,0.35)] dark:hover:bg-[#2994ff]"
          >
            立即下载
          </a>
        </div>

        <div className="flex items-center gap-2 md:hidden">
          <ThemeToggle />
          <button
            type="button"
            onClick={() => setMobileOpen((v) => !v)}
            className="inline-flex h-9 w-9 items-center justify-center rounded-lg border border-slate-900/12 bg-slate-900/[0.04] text-slate-700 dark:border-white/12 dark:bg-white/[0.04] dark:text-white/80"
            aria-label="切换导航菜单"
            aria-expanded={mobileOpen}
          >
            {mobileOpen ? <X className="h-4 w-4" /> : <Menu className="h-4 w-4" />}
          </button>
        </div>
      </div>

      {mobileOpen && (
        <div className="border-t border-slate-900/10 bg-white px-4 py-4 dark:border-white/10 dark:bg-[#0d1018] md:hidden">
          <nav className="flex flex-col gap-3">
            {NAV_ITEMS.map((item) => (
              <a
                key={item.href}
                href={item.href}
                onClick={() => setMobileOpen(false)}
                className="rounded-md px-2 py-1.5 text-sm text-slate-700 hover:bg-slate-900/[0.05] hover:text-slate-950 dark:text-white/80 dark:hover:bg-white/[0.05] dark:hover:text-white"
              >
                {item.label}
              </a>
            ))}
            <div className="mt-2 flex gap-2 border-t border-slate-900/10 pt-3 dark:border-white/10">
              <a
                href={REPO_URL}
                target="_blank"
                rel="noopener noreferrer"
                className="flex-1 rounded-lg border border-slate-900/12 bg-slate-900/[0.04] py-2 text-center text-sm text-slate-800 dark:border-white/12 dark:bg-white/[0.04] dark:text-white/85"
              >
                GitHub
              </a>
              <a
                href="#download"
                onClick={() => setMobileOpen(false)}
                className="flex-1 rounded-lg bg-[#007aff] py-2 text-center text-sm font-medium text-white dark:bg-[#0a84ff]"
              >
                立即下载
              </a>
            </div>
          </nav>
        </div>
      )}
    </header>
  );
}
