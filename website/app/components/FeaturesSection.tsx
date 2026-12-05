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
import { getCompatItems, SITE_COPY } from "../data/i18n";
import { useLocale } from "./LocaleContext";
import { SectionHeading, Stagger, fadeUp, spotlightHover } from "./motion/primitives";
import { McpGuardDemo } from "./features/McpGuardDemo";
import { JumpHostDemo } from "./features/JumpHostDemo";
import { SftpDrawerDemo } from "./features/SftpDrawerDemo";
import { VaultShortcutsDemo } from "./features/VaultShortcutsDemo";

const CARD_ICONS: Record<string, { icon: LucideIcon; demo: ReactNode }> = {
  "feat-mcp-guard": { icon: ShieldAlert, demo: <McpGuardDemo /> },
  "feat-topology": { icon: Network, demo: <JumpHostDemo /> },
  "feat-sftp": { icon: FolderSync, demo: <SftpDrawerDemo /> },
  "feat-vault": { icon: KeyRound, demo: <VaultShortcutsDemo /> },
};

export function FeaturesSection() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].features;
  const compatItems = getCompatItems(locale);

  return (
    <section
      id="features"
      className="relative border-b border-zinc-900/[0.06] bg-[#fafafa] py-20 dark:border-white/[0.06] dark:bg-[#07090e] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 md:flex-row md:items-end">
          <SectionHeading
            kicker={copy.kicker}
            title={
              <>
                {copy.titleLead}
                <span className="text-zinc-400 dark:text-zinc-500">{copy.titleMuted}</span>
              </>
            }
            desc={copy.desc}
          />
          <p className="font-mono text-xs text-zinc-400 dark:text-zinc-500">
            {copy.sideNote}
          </p>
        </div>

        {/* Balanced 2×2 spacious interactive grid */}
        <Stagger stagger={0.08} amount={0.08} className="mt-10 grid gap-5 lg:grid-cols-2">
          {copy.cards.map((card) => {
            const meta = CARD_ICONS[card.id];
            const Icon = meta.icon;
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
                <div className="min-h-0 flex-1 px-5 pb-5">{meta.demo}</div>
              </motion.article>
            );
          })}
        </Stagger>

        {/* Compact single-row migration & compatibility strip */}
        <div className="mt-8 flex flex-col items-start justify-between gap-3 rounded-2xl border border-zinc-900/[0.07] bg-zinc-50/70 px-5 py-4 dark:border-white/[0.07] dark:bg-white/[0.02] xl:flex-row xl:items-center">
          <div className="shrink-0">
            <span className="text-xs font-semibold text-zinc-900 dark:text-zinc-100">{copy.migrationTitle}</span>
            <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-400">{copy.migrationSubtitle}</span>
          </div>
          <div className="flex flex-wrap items-center gap-1.5">
            {compatItems.map((item) => (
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
