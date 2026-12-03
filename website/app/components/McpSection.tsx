"use client";

import { useState } from "react";
import { Check, Copy } from "lucide-react";
import { MCP_CONFIG_SNIPPET, MCP_TOOLS } from "../data/portus";

export function McpSection() {
  const [tab, setTab] = useState<"config" | "tools">("config");
  const [copied, setCopied] = useState(false);

  async function handleCopy() {
    try {
      await navigator.clipboard.writeText(MCP_CONFIG_SNIPPET);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      // Clipboard API unavailable
    }
  }

  return (
    <section
      id="mcp"
      className="scroll-mt-20 border-y border-slate-900/8 bg-white/75 py-20 dark:border-white/10 dark:bg-[#0d1018]/70 sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        <div className="grid grid-cols-1 items-start gap-12 lg:grid-cols-12">
          <div className="lg:col-span-6">
            <span className="inline-block font-mono text-xs font-semibold uppercase tracking-widest text-sky-600 dark:text-sky-400">
              AI-Ready stdio MCP
            </span>
            <h2 className="mt-2.5 text-3xl font-bold tracking-tight text-slate-900 dark:text-white sm:text-4xl">
              让 AI 安全连接你的服务器，每一步都在掌控之中
            </h2>
            <p className="mt-4 text-base leading-relaxed text-slate-600 dark:text-white/60">
              在桌面端 <strong className="font-medium text-slate-900 dark:text-white/85">设置 → MCP 服务</strong> 中选择客户端并一键复制配置即可接入。Portus 通过桌面应用完成策略校验、人工审批与审计回放。
            </p>

            <div className="mt-8 space-y-5">
              <div className="flex gap-4">
                <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-sky-500/25 bg-sky-500/10 font-mono text-xs font-semibold text-sky-700 dark:border-sky-400/30 dark:text-sky-300">
                  01
                </div>
                <div>
                  <h3 className="text-sm font-semibold text-slate-900 dark:text-white">
                    纯 stdio 传输，零常驻监听端口
                  </h3>
                  <p className="mt-1 text-sm leading-relaxed text-slate-600 dark:text-white/60">
                    AI 客户端按需执行{" "}
                    <code className="rounded bg-slate-900/[0.06] px-1.5 py-0.5 font-mono text-xs text-sky-700 dark:bg-white/[0.08] dark:text-sky-200">
                      Portus --mcp-stdio
                    </code>
                    ，服务随客户端退出，桌面端不监听任何本地端口。
                  </p>
                </div>
              </div>

              <div className="flex gap-4">
                <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-sky-500/25 bg-sky-500/10 font-mono text-xs font-semibold text-sky-700 dark:border-sky-400/30 dark:text-sky-300">
                  02
                </div>
                <div>
                  <h3 className="text-sm font-semibold text-slate-900 dark:text-white">
                    默认全禁止，按主机与工具独立授权
                  </h3>
                  <p className="mt-1 text-sm leading-relaxed text-slate-600 dark:text-white/60">
                    新主机默认授权状态为「禁止」，可在「主机授权与策略」中按主机精细配置，并按需启停任意 MCP 工具。
                  </p>
                </div>
              </div>

              <div className="flex gap-4">
                <div className="flex h-8 w-8 shrink-0 items-center justify-center rounded-lg border border-sky-500/25 bg-sky-500/10 font-mono text-xs font-semibold text-sky-700 dark:border-sky-400/30 dark:text-sky-300">
                  03
                </div>
                <div>
                  <h3 className="text-sm font-semibold text-slate-900 dark:text-white">
                    实时会话审批与离线自动拒绝
                  </h3>
                  <p className="mt-1 text-sm leading-relaxed text-slate-600 dark:text-white/60">
                    保持 Portus 运行即可在「实时会话与审批」中批准或拒绝敏感指令；桌面应用未运行时，需审批请求会自动拒绝。
                  </p>
                </div>
              </div>
            </div>
          </div>

          <div className="lg:col-span-6">
            <div className="overflow-hidden rounded-2xl border border-slate-900/12 bg-white shadow-[0_20px_50px_rgba(15,23,42,0.08)] dark:border-white/12 dark:bg-[#11141d] dark:shadow-[0_24px_60px_rgba(0,0,0,0.45)]">
              <div className="flex items-center justify-between border-b border-slate-900/10 bg-slate-50 px-4 py-3 dark:border-white/10 dark:bg-white/[0.03]">
                <div
                  role="tablist"
                  className="inline-flex gap-1 rounded-lg bg-slate-200/70 p-1 dark:bg-black/30"
                >
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab === "config"}
                    onClick={() => setTab("config")}
                    className={`rounded-md px-3 py-1 text-xs font-medium transition ${
                      tab === "config"
                        ? "bg-white text-slate-900 shadow-2xs dark:bg-white/12 dark:text-white dark:shadow-none"
                        : "text-slate-600 hover:text-slate-950 dark:text-white/55 dark:hover:text-white"
                    }`}
                  >
                    MCP 客户端配置
                  </button>
                  <button
                    type="button"
                    role="tab"
                    aria-selected={tab === "tools"}
                    onClick={() => setTab("tools")}
                    className={`rounded-md px-3 py-1 text-xs font-medium transition ${
                      tab === "tools"
                        ? "bg-white text-slate-900 shadow-2xs dark:bg-white/12 dark:text-white dark:shadow-none"
                        : "text-slate-600 hover:text-slate-950 dark:text-white/55 dark:hover:text-white"
                    }`}
                  >
                    内置 MCP 工具集
                  </button>
                </div>

                <button
                  type="button"
                  onClick={handleCopy}
                  className="inline-flex items-center gap-1.5 rounded-lg border border-slate-900/12 bg-white px-2.5 py-1 text-xs font-medium text-slate-700 transition hover:bg-slate-100 hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-white/80 dark:hover:bg-white/[0.08] dark:hover:text-white"
                >
                  {copied ? (
                    <>
                      <Check className="h-3.5 w-3.5 text-[#16a34a] dark:text-[#30d158]" />
                      <span className="text-[#16a34a] dark:text-[#30d158]">已复制</span>
                    </>
                  ) : (
                    <>
                      <Copy className="h-3.5 w-3.5" />
                      <span>复制配置</span>
                    </>
                  )}
                </button>
              </div>

              {tab === "config" ? (
                <div className="p-5">
                  <pre className="overflow-x-auto rounded-xl border border-slate-900/10 bg-[#0d111a] p-4 font-mono text-xs leading-relaxed text-sky-100 dark:border-white/10 dark:bg-[#090b10]">
                    <code>{MCP_CONFIG_SNIPPET}</code>
                  </pre>
                  <p className="mt-3 text-xs leading-relaxed text-slate-500 dark:text-white/50">
                    使用源码构建时，请将{" "}
                    <code className="font-mono text-slate-700 dark:text-white/75">command</code>{" "}
                    替换为本地编译产物的绝对路径；Windows / Linux 对应指向{" "}
                    <code className="font-mono text-slate-700 dark:text-white/75">Portus.exe</code> 或{" "}
                    <code className="font-mono text-slate-700 dark:text-white/75">Portus</code> 二进制。
                  </p>
                </div>
              ) : (
                <div className="divide-y divide-slate-900/8 p-2 dark:divide-white/8">
                  {MCP_TOOLS.map((tool) => (
                    <div
                      key={tool.name}
                      className="flex flex-col gap-1 rounded-lg px-3.5 py-3 hover:bg-slate-900/[0.03] dark:hover:bg-white/[0.03]"
                    >
                      <code className="font-mono text-xs font-medium text-sky-700 dark:text-sky-300">
                        {tool.name}
                      </code>
                      <span className="text-xs text-slate-600 dark:text-white/60">
                        {tool.desc}
                      </span>
                    </div>
                  ))}
                </div>
              )}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
