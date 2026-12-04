"use client";

import type { ReactNode } from "react";
import { motion } from "motion/react";
import {
  FolderSync,
  KeyRound,
  Network,
  ShieldAlert,
  type LucideIcon,
} from "lucide-react";
import { COMPAT_ITEMS } from "../data/portus";
import { SectionHeading, Stagger, fadeUp, spotlightHover } from "./motion/primitives";
import { McpGuardDemo } from "./features/McpGuardDemo";
import { JumpHostDemo } from "./features/JumpHostDemo";
import { SftpDrawerDemo } from "./features/SftpDrawerDemo";
import { VaultShortcutsDemo } from "./features/VaultShortcutsDemo";

interface FeatureCard {
  id: string;
  icon: LucideIcon;
  title: string;
  description: string;
  demo: ReactNode;
}

const CARDS: FeatureCard[] = [
  {
    id: "feat-mcp-guard",
    icon: ShieldAlert,
    title: "MCP 策略审批与高危命令拦截",
    description:
      "按主机默认禁止授权，破坏性指令直接拦截，修改类命令经桌面端弹窗人工批准后放行并记录审计。",
    demo: <McpGuardDemo />,
  },
  {
    id: "feat-topology",
    icon: Network,
    title: "多级跳板机与端口转发拓扑",
    description:
      "内置异步 russh 引擎，支持 ProxyJump 多跳代理、Local / Remote / SOCKS5 隧道统一托管与配置导出。",
    demo: <JumpHostDemo />,
  },
  {
    id: "feat-sftp",
    icon: FolderSync,
    title: "SFTP 文件抽屉与路径注入",
    description:
      "⌘⇧E 随时在终端右侧浏览远端目录，256 KiB 四路并发上传下载，点击远端文件一键注入完整路径。",
    demo: <SftpDrawerDemo />,
  },
  {
    id: "feat-vault",
    icon: KeyRound,
    title: "AES-256-GCM 加密金库与快捷键",
    description:
      "使用 Argon2id（mmap 派生即时释放）与 AES-256-GCM 导出 .portus-vault 加密迁移包，原生键盘流操作。",
    demo: <VaultShortcutsDemo />,
  },
];

export function FeaturesSection() {
  return (
    <section
      id="features"
      className="relative border-b border-zinc-900/[0.06] bg-[#fafafa] py-20 dark:border-white/[0.06] dark:bg-[#07090e] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 md:flex-row md:items-end">
          <SectionHeading
            kicker="Core Capabilities"
            title={
              <>
                把顺手与安全感，<span className="text-zinc-400 dark:text-zinc-500">做到细节里</span>
              </>
            }
            desc="围绕日常终端连接、多跳排障、文件传输与 AI 协同打磨的核心工作流。下方每张卡片都可以直接上手操作。"
          />
          <p className="font-mono text-xs text-zinc-400 dark:text-zinc-500">
            同时内置 Docker 实时日志、中文 IME 与多标签分屏
          </p>
        </div>

        {/* Balanced 2×2 spacious interactive grid */}
        <Stagger stagger={0.08} amount={0.08} className="mt-10 grid gap-5 lg:grid-cols-2">
          {CARDS.map((card) => {
            const Icon = card.icon;
            return (
              <motion.article
                key={card.id}
                id={card.id}
                variants={fadeUp}
                onPointerMove={spotlightHover}
                className="spotlight-card surface-card group relative flex scroll-mt-24 flex-col overflow-hidden rounded-2xl transition-colors hover:border-zinc-900/18 dark:hover:border-white/18"
              >
                <div className="flex items-start gap-3.5 p-5 pb-4">
                  <span className="inline-flex h-9 w-9 shrink-0 items-center justify-center rounded-xl border border-zinc-900/[0.08] bg-zinc-50 text-zinc-700 transition-colors group-hover:border-sky-600/25 group-hover:text-[#0066d6] dark:border-white/[0.09] dark:bg-white/[0.04] dark:text-zinc-300 dark:group-hover:border-sky-400/30 dark:group-hover:text-sky-400">
                    <Icon className="h-4 w-4" />
                  </span>
                  <div className="min-w-0">
                    <h3 className="text-[15.5px] font-semibold tracking-tight text-zinc-950 dark:text-white">
                      {card.title}
                    </h3>
                    <p className="mt-1 text-[13px] leading-relaxed text-zinc-500 dark:text-zinc-400">
                      {card.description}
                    </p>
                  </div>
                </div>
                <div className="min-h-0 flex-1 px-5 pb-5">{card.demo}</div>
              </motion.article>
            );
          })}
        </Stagger>

        {/* Compact single-row migration & compatibility strip */}
        <div className="mt-8 flex flex-col items-start justify-between gap-3 rounded-2xl border border-zinc-900/[0.07] bg-zinc-50/70 px-5 py-4 dark:border-white/[0.07] dark:bg-white/[0.02] xl:flex-row xl:items-center">
          <div className="shrink-0">
            <span className="text-xs font-semibold text-zinc-900 dark:text-zinc-100">无缝迁移已有配置</span>
            <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-400">即刻接管日常 SSH 环境</span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {COMPAT_ITEMS.map((item) => (
              <div
                key={item.name}
                title={`${item.name} · ${item.note}`}
                className="inline-flex items-center gap-1.5 rounded-lg border border-zinc-900/[0.07] bg-white px-2.5 py-1 font-mono text-[11px] font-medium text-zinc-700 transition hover:border-zinc-900/18 dark:border-white/[0.08] dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/18"
              >
                <span className="h-1.5 w-1.5 rounded-full bg-[#007aff]/70 dark:bg-sky-400/70" />
                <span>{item.name}</span>
              </div>
            ))}
          </div>
        </div>
      </div>
    </section>
  );
}
