"use client";

import { useState } from "react";
import { Check, Copy, Download, Globe, Info, Terminal } from "lucide-react";
import {
  LatestReleaseData,
  RELEASES_URL,
  SOURCE_COMMANDS,
} from "../data/portus";
import {
  DOWNLOAD_ROUTES,
  DownloadRouteMode,
  useDownloadRoute,
} from "./DownloadRouteContext";
import { useDetectedPlatform } from "./useDetectedPlatform";

type SourceTab = "macos" | "linux" | "windows";

export function DownloadSection({ release }: { release: LatestReleaseData }) {
  const detectedPlatform = useDetectedPlatform();
  const { mode, setMode, activeRoute, detectedRoute, probing, resolveUrl } =
    useDownloadRoute();
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [sourceTab, setSourceTab] = useState<SourceTab>("macos");

  async function copyText(key: string, text: string) {
    try {
      await navigator.clipboard.writeText(text);
      setCopiedKey(key);
      setTimeout(() => {
        setCopiedKey((prev) => (prev === key ? null : prev));
      }, 1800);
    } catch {
      // Clipboard API unavailable
    }
  }

  return (
    <section
      id="download"
      className="scroll-mt-20 border-t border-slate-900/10 bg-gradient-to-b from-white to-[#f5f7fb] py-20 dark:border-white/10 dark:from-[#0d1018] dark:to-[#090b10] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        <div className="mx-auto max-w-2xl text-center">
          <span className="inline-block font-mono text-xs font-semibold uppercase tracking-widest text-sky-600 dark:text-sky-400">
            Downloads · {release.tag}
          </span>
          <h2 className="mt-2.5 text-3xl font-bold tracking-tight text-slate-900 dark:text-white sm:text-4xl">
            下载 Portus {release.tag}
          </h2>
          <p className="mt-3 text-sm leading-relaxed text-slate-600 dark:text-white/60 sm:text-base">
            全平台安装包自动同步自{" "}
            <a
              href={release.releaseUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="text-sky-600 underline decoration-sky-500/35 underline-offset-4 hover:text-sky-700 dark:text-sky-300 dark:decoration-sky-400/35 dark:hover:text-sky-200"
            >
              GitHub Releases ({release.tag})
            </a>
            ，支持点击下方直接下载或核验 SHA-256 摘要。
          </p>

          <div className="mt-6 inline-flex flex-wrap items-center justify-center gap-2 rounded-xl border border-slate-900/10 bg-white/90 p-1.5 shadow-2xs dark:border-white/12 dark:bg-[#111520] dark:shadow-none">
            <span className="inline-flex items-center gap-1.5 px-2.5 text-xs text-slate-500 dark:text-white/55">
              <Globe className="h-3.5 w-3.5 text-sky-600 dark:text-sky-400" />
              <span>下载线路</span>
            </span>
            {(
              [
                {
                  id: "auto" as DownloadRouteMode,
                  label: probing
                    ? "自动检测中..."
                    : `自动 (${DOWNLOAD_ROUTES[detectedRoute].shortLabel})`,
                },
                { id: "direct" as DownloadRouteMode, label: "GitHub 直连" },
                { id: "ghfast" as DownloadRouteMode, label: "ghfast.top 加速" },
                { id: "ghproxy" as DownloadRouteMode, label: "gh-proxy 镜像" },
              ]
            ).map((option) => (
              <button
                key={option.id}
                type="button"
                onClick={() => setMode(option.id)}
                className={`rounded-lg px-3 py-1 text-xs font-medium transition ${
                  mode === option.id
                    ? "bg-[#007aff] text-white shadow-2xs dark:bg-[#0a84ff]"
                    : "text-slate-600 hover:bg-slate-900/[0.05] hover:text-slate-950 dark:text-white/65 dark:hover:bg-white/[0.06] dark:hover:text-white"
                }`}
              >
                {option.label}
              </button>
            ))}
          </div>
          {activeRoute !== "direct" && (
            <p className="mt-2 text-xs text-sky-700 dark:text-sky-300/85">
              已切换至 {DOWNLOAD_ROUTES[activeRoute].label}，下载后可对照下方 SHA-256 校验包完整性
            </p>
          )}
        </div>

        <div className="mt-12 grid grid-cols-1 gap-5 md:grid-cols-2">
          {release.assets.map((asset) => {
            const isRecommended = detectedPlatform === asset.id;
            const isCopied = copiedKey === asset.id;

            return (
              <div
                key={asset.id}
                className={`flex flex-col justify-between rounded-2xl border p-6 transition ${
                  isRecommended
                    ? "border-[#007aff]/45 bg-gradient-to-b from-sky-50 to-white shadow-[0_14px_36px_rgba(0,122,255,0.12)] dark:border-[#0a84ff]/60 dark:from-[#0a84ff]/[0.12] dark:to-[#111520] dark:shadow-[0_14px_40px_rgba(10,132,255,0.16)]"
                    : "border-slate-900/10 bg-white shadow-xs hover:border-slate-900/20 dark:border-white/12 dark:bg-[#10131c]/90 dark:shadow-none dark:hover:border-white/22"
                }`}
              >
                <div>
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex items-center gap-2">
                      <span className="text-xs font-semibold uppercase tracking-wider text-sky-600 dark:text-sky-300">
                        {asset.osLabel}
                      </span>
                      {isRecommended && (
                        <span className="rounded-full bg-[#007aff]/12 px-2 py-0.5 text-[11px] font-medium text-[#0066d6] dark:bg-[#0a84ff]/20 dark:text-sky-200">
                          当前设备推荐
                        </span>
                      )}
                    </div>
                    <span className="rounded-md border border-slate-900/12 bg-slate-100 px-2 py-0.5 font-mono text-[11px] text-slate-600 dark:border-white/12 dark:bg-white/[0.05] dark:text-white/70">
                      {asset.archLabel}
                    </span>
                  </div>

                  <h3 className="mt-3 break-all font-mono text-base font-semibold text-slate-900 dark:text-white">
                    {asset.fileName}
                  </h3>
                  <p className="mt-1.5 text-sm text-slate-600 dark:text-white/60">
                    {asset.description}
                    {asset.sizeLabel && (
                      <>
                        {" "}·{" "}
                        <span className="font-mono text-slate-800 dark:text-white/80">
                          {asset.sizeLabel}
                        </span>
                      </>
                    )}
                  </p>
                </div>

                <div className="mt-6 space-y-3">
                  <a
                    href={resolveUrl(asset.url)}
                    className={`inline-flex w-full items-center justify-center gap-2 rounded-xl px-4 py-3 text-sm font-semibold transition ${
                      isRecommended
                        ? "bg-[#007aff] text-white hover:bg-[#0066d6] dark:bg-[#0a84ff] dark:hover:bg-[#2994ff]"
                        : "border border-slate-900/12 bg-slate-100 text-slate-800 hover:bg-slate-200/80 dark:border-white/15 dark:bg-white/[0.06] dark:text-white dark:hover:bg-white/[0.11]"
                    }`}
                  >
                    <Download className="h-4 w-4" />
                    <span>{asset.buttonLabel}</span>
                  </a>

                  {asset.sha256 && (
                    <div className="flex items-center justify-between gap-2 rounded-lg border border-slate-900/8 bg-slate-50 px-3 py-2 dark:border-white/8 dark:bg-black/25">
                      <div className="flex min-w-0 items-center gap-2">
                        <span className="shrink-0 font-mono text-[10px] uppercase tracking-wider text-slate-400 dark:text-white/40">
                          SHA-256
                        </span>
                        <code className="truncate font-mono text-[11px] text-slate-600 dark:text-white/65">
                          {asset.sha256}
                        </code>
                      </div>
                      <button
                        type="button"
                        onClick={() => copyText(asset.id, asset.sha256!)}
                        className="inline-flex shrink-0 items-center gap-1 rounded border border-slate-900/12 bg-white px-2 py-1 text-[11px] text-slate-700 transition hover:bg-slate-100 hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.05] dark:text-white/75 dark:hover:bg-white/[0.1] dark:hover:text-white"
                      >
                        {isCopied ? (
                          <>
                            <Check className="h-3 w-3 text-[#16a34a] dark:text-[#30d158]" />
                            <span className="text-[#16a34a] dark:text-[#30d158]">已复制</span>
                          </>
                        ) : (
                          <>
                            <Copy className="h-3 w-3" />
                            <span>复制</span>
                          </>
                        )}
                      </button>
                    </div>
                  )}
                </div>
              </div>
            );
          })}
        </div>

        {/* Signing & Release History Notice */}
        <div className="mt-6 flex items-start gap-3 rounded-xl border border-amber-500/30 bg-amber-50 p-4 text-xs leading-relaxed text-amber-900 dark:border-amber-400/25 dark:bg-amber-500/[0.07] dark:text-amber-100/85 sm:text-sm">
          <Info className="mt-0.5 h-4 w-4 shrink-0 text-amber-600 dark:text-amber-300" />
          <div>
            <strong className="font-semibold text-amber-950 dark:text-amber-200">
              签名与安装说明：
            </strong>
            macOS DMG 使用 ad-hoc 签名，尚未进行 Apple 公证（首次启动如遇系统提示，可在「系统设置 → 隐私与安全性」中选择「仍要打开」）；Windows 与 Linux 安装包目前未签名。需要历史版本可前往{" "}
            <a
              href={RELEASES_URL}
              target="_blank"
              rel="noopener noreferrer"
              className="font-medium text-amber-950 underline decoration-amber-700/40 underline-offset-4 hover:text-sky-700 dark:text-white dark:decoration-white/35 dark:hover:text-sky-200"
            >
              全部 GitHub Releases
            </a>
            。
          </div>
        </div>

        {/* Source Build Block */}
        <div
          id="source-build"
          className="mt-12 scroll-mt-24 overflow-hidden rounded-2xl border border-slate-900/12 bg-white shadow-xs dark:border-white/12 dark:bg-[#10131c] dark:shadow-none"
        >
          <div className="flex flex-wrap items-center justify-between gap-4 border-b border-slate-900/10 bg-slate-50 px-5 py-4 dark:border-white/10 dark:bg-white/[0.025]">
            <div className="flex items-center gap-2.5">
              <Terminal className="h-4 w-4 text-sky-600 dark:text-sky-400" />
              <div>
                <h3 className="text-sm font-semibold text-slate-900 dark:text-white">
                  从源码构建运行
                </h3>
                <p className="text-xs text-slate-500 dark:text-white/50">
                  {SOURCE_COMMANDS[sourceTab].note}
                </p>
              </div>
            </div>

            <div className="flex flex-wrap items-center gap-2">
              <div
                role="tablist"
                className="inline-flex rounded-lg border border-slate-900/10 bg-slate-200/70 p-1 dark:border-white/10 dark:bg-black/30"
              >
                {(Object.keys(SOURCE_COMMANDS) as SourceTab[]).map((key) => (
                  <button
                    key={key}
                    type="button"
                    role="tab"
                    aria-selected={sourceTab === key}
                    onClick={() => setSourceTab(key)}
                    className={`rounded-md px-3 py-1 text-xs font-medium transition ${
                      sourceTab === key
                        ? "bg-white text-slate-900 shadow-2xs dark:bg-white/12 dark:text-white dark:shadow-none"
                        : "text-slate-600 hover:text-slate-950 dark:text-white/55 dark:hover:text-white"
                    }`}
                  >
                    {SOURCE_COMMANDS[key].label}
                  </button>
                ))}
              </div>

              <button
                type="button"
                onClick={() => copyText("source", SOURCE_COMMANDS[sourceTab].cmd)}
                className="inline-flex items-center gap-1.5 rounded-lg border border-slate-900/12 bg-white px-3 py-1.5 text-xs font-medium text-slate-700 transition hover:bg-slate-100 hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-white/80 dark:hover:bg-white/[0.08] dark:hover:text-white"
              >
                {copiedKey === "source" ? (
                  <>
                    <Check className="h-3.5 w-3.5 text-[#16a34a] dark:text-[#30d158]" />
                    <span className="text-[#16a34a] dark:text-[#30d158]">已复制</span>
                  </>
                ) : (
                  <>
                    <Copy className="h-3.5 w-3.5" />
                    <span>复制命令</span>
                  </>
                )}
              </button>
            </div>
          </div>

          <div className="p-5">
            <pre className="overflow-x-auto rounded-xl border border-slate-900/10 bg-[#0d111a] p-4 font-mono text-xs leading-relaxed text-sky-100 dark:border-white/10 dark:bg-[#080a0f]">
              <code>{SOURCE_COMMANDS[sourceTab].cmd}</code>
            </pre>
          </div>
        </div>
      </div>
    </section>
  );
}
