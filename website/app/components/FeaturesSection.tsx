import {
  Terminal,
  Server,
  FolderSync,
  Workflow,
  ShieldCheck,
  Bot,
} from "lucide-react";
import { FEATURES, FeatureItem } from "../data/portus";

const ICON_MAP: Record<string, typeof Terminal> = {
  terminal: Terminal,
  hosts: Server,
  sftp: FolderSync,
  tunnels: Workflow,
  vault: ShieldCheck,
  mcp: Bot,
};

const ACCENT_CLASSES: Record<FeatureItem["accent"], string> = {
  blue: "border-blue-500/25 bg-blue-500/10 text-blue-600 dark:border-blue-400/25 dark:bg-blue-500/12 dark:text-blue-300",
  cyan: "border-sky-500/25 bg-sky-500/10 text-sky-600 dark:border-sky-400/25 dark:bg-sky-500/12 dark:text-sky-300",
  green: "border-emerald-500/25 bg-emerald-500/10 text-emerald-700 dark:border-emerald-400/25 dark:bg-emerald-500/12 dark:text-emerald-300",
  amber: "border-amber-500/25 bg-amber-500/10 text-amber-700 dark:border-amber-400/25 dark:bg-amber-500/12 dark:text-amber-300",
  indigo: "border-indigo-500/25 bg-indigo-500/10 text-indigo-700 dark:border-indigo-400/25 dark:bg-indigo-500/12 dark:text-indigo-300",
  violet: "border-sky-500/35 bg-sky-500/12 text-sky-700 dark:border-cyan-400/35 dark:bg-cyan-500/15 dark:text-cyan-200",
};

export function FeaturesSection({ macosSizeLabel }: { macosSizeLabel: string }) {
  const highlights = [
    {
      value: "44.4%",
      label: "终端网格解析耗时最高下降",
      detail: "16 MiB 密集输出 A/B 实测（96 B 分块）",
    },
    {
      value: macosSizeLabel,
      label: "macOS arm64 安装包",
      detail: "Rust Release LTO 极限体积优化，零 Electron 开销",
    },
    {
      value: "0 监听端口",
      label: "纯 stdio 本地 MCP 协议",
      detail: "AI 客户端按需拉起，主机授权默认全禁止",
    },
    {
      value: "4 大协议",
      label: "SSH · Mosh · Telnet · Serial",
      detail: "覆盖云主机、多级跳板、弱网漫游与硬件串口",
    },
  ];

  return (
    <>
      {/* Highlight Metrics Strip */}
      <section className="border-y border-slate-900/8 bg-white/60 py-10 dark:border-white/10 dark:bg-white/[0.02]">
        <div className="mx-auto max-w-6xl px-4 sm:px-6">
          <div className="grid grid-cols-1 gap-4 sm:grid-cols-2 lg:grid-cols-4">
            {highlights.map((item) => (
              <div
                key={item.label}
                className="rounded-xl border border-slate-900/10 bg-white p-5 shadow-xs dark:border-white/10 dark:bg-[#10131c]/80 dark:shadow-none"
              >
                <div className="bg-gradient-to-r from-slate-900 to-[#007aff] bg-clip-text font-mono text-2xl font-bold tracking-tight text-transparent dark:from-white dark:to-sky-200 sm:text-3xl">
                  {item.value}
                </div>
                <div className="mt-1.5 text-sm font-medium text-slate-900 dark:text-white/90">
                  {item.label}
                </div>
                <div className="mt-1 text-xs leading-relaxed text-slate-500 dark:text-white/50">
                  {item.detail}
                </div>
              </div>
            ))}
          </div>
        </div>
      </section>

      {/* Core Features Grid */}
      <section id="features" className="scroll-mt-20 py-20 sm:py-24">
        <div className="mx-auto max-w-6xl px-4 sm:px-6">
          <div className="max-w-2xl">
            <span className="inline-block font-mono text-xs font-semibold uppercase tracking-widest text-sky-600 dark:text-sky-400">
              Core Capabilities
            </span>
            <h2 className="mt-2.5 text-3xl font-bold tracking-tight text-slate-900 dark:text-white sm:text-4xl">
              一个原生工作台，覆盖本地开发与远端运维全链路
            </h2>
            <p className="mt-4 text-base leading-relaxed text-slate-600 dark:text-white/60">
              从本地 Shell、多跳 SSH、文件传输与端口转发，到内置 Docker 实时日志与 AI 助手受控接入，开箱即用。
            </p>
          </div>

          <div className="mt-12 grid grid-cols-1 gap-5 md:grid-cols-2 lg:grid-cols-3">
            {FEATURES.map((feature) => {
              const Icon = ICON_MAP[feature.id] ?? Terminal;
              return (
                <article
                  key={feature.id}
                  className={`flex flex-col justify-between rounded-2xl border p-6 transition hover:-translate-y-0.5 ${
                    feature.highlight
                      ? "border-sky-500/35 bg-gradient-to-b from-sky-50 to-white shadow-[0_12px_36px_rgba(14,165,233,0.10)] dark:border-sky-400/35 dark:from-sky-500/[0.09] dark:to-[#111520] dark:shadow-[0_12px_40px_rgba(14,165,233,0.12)]"
                      : "border-slate-900/10 bg-white shadow-xs hover:border-slate-900/20 dark:border-white/10 dark:bg-[#10131c]/85 dark:shadow-none dark:hover:border-white/20"
                  }`}
                >
                  <div>
                    <div
                      className={`inline-flex h-11 w-11 items-center justify-center rounded-xl border ${
                        ACCENT_CLASSES[feature.accent]
                      }`}
                    >
                      <Icon className="h-5 w-5" />
                    </div>
                    <h3 className="mt-5 text-lg font-semibold text-slate-900 dark:text-white">
                      {feature.title}
                    </h3>
                    <p className="mt-2.5 text-sm leading-relaxed text-slate-600 dark:text-white/60">
                      {feature.description}
                    </p>
                  </div>

                  <ul className="mt-5 flex flex-wrap gap-2">
                    {feature.tags.map((tag) => (
                      <li
                        key={tag}
                        className="rounded-md border border-slate-900/10 bg-slate-100/80 px-2.5 py-1 font-mono text-[11px] text-slate-700 dark:border-white/10 dark:bg-white/[0.04] dark:text-white/70"
                      >
                        {tag}
                      </li>
                    ))}
                  </ul>
                </article>
              );
            })}
          </div>
        </div>
      </section>
    </>
  );
}
