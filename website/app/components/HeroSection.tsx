"use client";

import { useState } from "react";
import Image from "next/image";
import { Download, Terminal, Layers } from "lucide-react";
import type { LatestReleaseData } from "../data/portus";
import { useDetectedPlatform } from "./useDetectedPlatform";

type ShowcaseView = "terminal" | "hosts";

export function HeroSection({ release }: { release: LatestReleaseData }) {
  const [activeView, setActiveView] = useState<ShowcaseView>("terminal");
  const detectedPlatform = useDetectedPlatform();
  const primaryAsset = release.assets.find((item) => item.id === detectedPlatform);

  return (
    <section id="top" className="relative overflow-hidden pt-16 pb-16 sm:pt-24 sm:pb-24">
      {/* Ambient Background Glow */}
      <div
        aria-hidden="true"
        className="pointer-events-none absolute inset-x-0 -top-40 -z-10 flex justify-center overflow-hidden"
      >
        <div className="h-[460px] w-[960px] rounded-full bg-[radial-gradient(circle_at_35%_40%,rgba(14,165,233,0.16),transparent_55%),radial-gradient(circle_at_70%_55%,rgba(99,102,241,0.14),transparent_58%)] blur-3xl dark:bg-[radial-gradient(circle_at_35%_40%,rgba(56,189,248,0.18),transparent_55%),radial-gradient(circle_at_70%_55%,rgba(99,102,241,0.18),transparent_58%)]" />
      </div>

      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        <div className="mx-auto max-w-3xl text-center">
          <div className="inline-flex items-center gap-2 rounded-full border border-slate-900/12 bg-white/80 px-3.5 py-1.5 text-xs font-medium text-slate-700 shadow-xs backdrop-blur dark:border-white/12 dark:bg-white/[0.04] dark:text-white/80 dark:shadow-none">
            <span className="h-2 w-2 rounded-full bg-[#16a34a] shadow-[0_0_10px_#16a34a] dark:bg-[#30d158] dark:shadow-[0_0_10px_#30d158]" />
            <span>
              {release.tag} {release.source === "fallback" ? "备用发行版本" : "正式发布"} · Rust + GPUI 原生构建 · macOS / Windows / Linux
            </span>
          </div>

          <h1 className="mt-6 text-4xl font-bold tracking-tight text-slate-900 dark:text-white sm:text-5xl lg:text-6xl lg:leading-[1.12]">
            为工程师与 AI 时代打造的
            <span className="mt-1 block bg-gradient-to-r from-[#007aff] via-sky-500 to-indigo-600 bg-clip-text text-transparent dark:from-sky-300 dark:via-blue-400 dark:to-indigo-400">
              原生终端与 SSH 工作台
            </span>
          </h1>

          <p className="mx-auto mt-6 max-w-2xl text-base leading-relaxed text-slate-600 dark:text-white/65 sm:text-lg">
            告别臃肿的 Web 套壳终端。Portus 基于 Rust 与 GPUI GPU 加速引擎构建，集本地终端、SSH / Mosh / Telnet / 串口、SFTP 文件抽屉、Docker 实时日志与本地 stdio MCP 服务于一体。
          </p>

          <div className="mt-9 flex flex-col items-center justify-center gap-3 sm:flex-row">
            <a
              href={primaryAsset?.url ?? "#download"}
              className="inline-flex w-full items-center justify-center gap-2.5 rounded-xl bg-[#007aff] px-6 py-3.5 text-sm font-semibold text-white shadow-[0_12px_30px_rgba(0,122,255,0.28)] transition hover:-translate-y-0.5 hover:bg-[#0066d6] dark:bg-[#0a84ff] dark:shadow-[0_12px_32px_rgba(10,132,255,0.36)] dark:hover:bg-[#2994ff] sm:w-auto"
            >
              <Download className="h-4 w-4" />
              <span>{primaryAsset?.buttonLabel ?? "选择平台下载"}</span>
              {primaryAsset && (
                <span className="rounded-md bg-white/20 px-2 py-0.5 font-mono text-[11px] font-medium text-white">
                  {release.tag}{primaryAsset.sizeLabel && ` · ${primaryAsset.sizeLabel}`}
                </span>
              )}
            </a>

            {primaryAsset && (
              <a
                href="#download"
                className="inline-flex w-full items-center justify-center rounded-xl border border-slate-900/12 bg-white px-5 py-3.5 text-sm font-medium text-slate-800 shadow-xs transition hover:border-slate-900/25 hover:bg-slate-50 dark:border-white/15 dark:bg-white/[0.05] dark:text-white/90 dark:shadow-none dark:hover:border-white/25 dark:hover:bg-white/[0.09] sm:w-auto"
              >
                查看全部平台下载
              </a>
            )}

            <a
              href="#source-build"
              className="inline-flex w-full items-center justify-center rounded-xl px-4 py-3.5 text-sm font-medium text-slate-600 transition hover:text-slate-950 dark:text-white/65 dark:hover:text-white sm:w-auto"
            >
              从源码运行
            </a>
          </div>

          <p className="mt-4 text-xs text-slate-500 dark:text-white/45">
            全部发行包由 GitHub Actions 在四平台自动编译与校验 ·{" "}
            <a
              href={release.releaseUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="underline decoration-slate-900/20 underline-offset-4 transition hover:text-slate-900 dark:decoration-white/25 dark:hover:text-white/80"
            >
              查看 {release.tag} Release 详情
            </a>
          </p>
        </div>

        {/* Interactive Product Window Showcase */}
        <div
          id="showcase"
          className="mt-14 scroll-mt-24 overflow-hidden rounded-2xl border border-slate-900/15 bg-white shadow-[0_28px_70px_rgba(15,23,42,0.16)] dark:border-white/15 dark:bg-[#12151e]/90 dark:shadow-[0_32px_90px_rgba(0,0,0,0.65)]"
        >
          <div className="flex flex-wrap items-center justify-between gap-3 border-b border-slate-900/10 bg-slate-100/90 px-4 py-3 dark:border-white/10 dark:bg-[#171b26]/90">
            <div className="flex items-center gap-2" aria-hidden="true">
              <span className="h-3 w-3 rounded-full bg-[#ff5f57]" />
              <span className="h-3 w-3 rounded-full bg-[#febc2e]" />
              <span className="h-3 w-3 rounded-full bg-[#28c840]" />
            </div>

            <div
              role="tablist"
              aria-label="产品界面视图切换"
              className="inline-flex rounded-lg border border-slate-900/10 bg-slate-200/70 p-1 dark:border-white/10 dark:bg-black/30"
            >
              <button
                type="button"
                role="tab"
                aria-selected={activeView === "terminal"}
                onClick={() => setActiveView("terminal")}
                className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium transition ${
                  activeView === "terminal"
                    ? "bg-[#007aff] text-white shadow-sm dark:bg-[#0a84ff]"
                    : "text-slate-600 hover:text-slate-950 dark:text-white/60 dark:hover:text-white"
                }`}
              >
                <Terminal className="h-3.5 w-3.5" />
                <span>SSH 终端与 SFTP 抽屉</span>
              </button>
              <button
                type="button"
                role="tab"
                aria-selected={activeView === "hosts"}
                onClick={() => setActiveView("hosts")}
                className={`inline-flex items-center gap-1.5 rounded-md px-3 py-1.5 text-xs font-medium transition ${
                  activeView === "hosts"
                    ? "bg-[#007aff] text-white shadow-sm dark:bg-[#0a84ff]"
                    : "text-slate-600 hover:text-slate-950 dark:text-white/60 dark:hover:text-white"
                }`}
              >
                <Layers className="h-3.5 w-3.5" />
                <span>主机分组与协议工作台</span>
              </button>
            </div>

            <div className="hidden items-center gap-1.5 text-xs text-slate-500 dark:text-white/45 sm:flex">
              <kbd className="rounded border border-slate-900/15 bg-white px-1.5 py-0.5 font-mono text-[11px] text-slate-700 shadow-2xs dark:border-white/15 dark:bg-white/[0.06] dark:text-white/75 dark:shadow-none">
                ⌘K
              </kbd>
              <span>快速连接</span>
            </div>
          </div>

          <div className="relative bg-[#0b0d13]">
            {activeView === "terminal" ? (
              <Image
                src="/images/ssh-terminal.png"
                alt="Portus SSH 终端与右侧 SFTP 文件抽屉界面截图"
                width={1440}
                height={900}
                className="h-auto w-full object-cover"
                priority
              />
            ) : (
              <Image
                src="/images/hosts.png"
                alt="Portus 按分组与协议展示的主机管理工作台界面截图"
                width={1440}
                height={900}
                className="h-auto w-full object-cover"
                priority
              />
            )}
          </div>
        </div>
      </div>
    </section>
  );
}
