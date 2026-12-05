"use client";

import { useState } from "react";
import Image from "next/image";
import { AnimatePresence, motion } from "motion/react";
import { Download, ExternalLink, Copy, Check } from "lucide-react";
import { localizeReleaseAsset, SITE_COPY } from "../data/i18n";
import {
  RELEASES_URL,
  type LatestReleaseData,
  type PlatformId,
  type ReleaseAsset,
} from "../data/portus";
import { getDownloadMirrors } from "../data/releaseAssets";
import { useLocale } from "./LocaleContext";
import { useDetectedPlatform } from "./useDetectedPlatform";
import { Reveal, Stagger, fadeUp } from "./motion/primitives";

type MacArch = "macos-arm64" | "macos-x86_64";

const PLATFORM_ICONS: Record<PlatformId, { src: string; alt: string; invertDark?: boolean }> = {
  "macos-arm64": { src: "/images/platforms/macos.svg", alt: "macOS", invertDark: true },
  "macos-x86_64": { src: "/images/platforms/macos.svg", alt: "macOS", invertDark: true },
  "windows-x86_64": { src: "/images/platforms/windows.svg", alt: "Windows" },
  "linux-x86_64": { src: "/images/platforms/linux.svg", alt: "Linux" },
};

function formatPublishDate(publishedAt: string | null): string | null {
  if (!publishedAt) return null;
  const date = new Date(publishedAt);
  if (Number.isNaN(date.getTime())) return null;
  return date.toISOString().slice(0, 10);
}

export function DownloadSection({ release }: { release: LatestReleaseData }) {
  const locale = useLocale();
  const copy = SITE_COPY[locale].download;
  const detectedPlatform = useDetectedPlatform();
  const [copiedKey, setCopiedKey] = useState<string | null>(null);
  const [selectedMacArch, setSelectedMacArch] = useState<MacArch | null>(null);
  const publishDate = formatPublishDate(release.publishedAt);

  const macArmRaw = release.assets.find((a) => a.id === "macos-arm64");
  const macIntelRaw = release.assets.find((a) => a.id === "macos-x86_64");
  const winPkgRaw = release.assets.find((a) => a.id === "windows-x86_64");
  const linuxPkgRaw = release.assets.find((a) => a.id === "linux-x86_64");

  const macArm = macArmRaw ? localizeReleaseAsset(macArmRaw, locale) : undefined;
  const macIntel = macIntelRaw ? localizeReleaseAsset(macIntelRaw, locale) : undefined;
  const winPkg = winPkgRaw ? localizeReleaseAsset(winPkgRaw, locale) : undefined;
  const linuxPkg = linuxPkgRaw ? localizeReleaseAsset(linuxPkgRaw, locale) : undefined;

  const activeMacArch: MacArch =
    selectedMacArch ?? (detectedPlatform === "macos-x86_64" ? "macos-x86_64" : "macos-arm64");
  const activeMacPkg =
    (activeMacArch === "macos-x86_64" ? macIntel : macArm) ?? macArm ?? macIntel;

  const isMacDetected =
    detectedPlatform === "macos-arm64" || detectedPlatform === "macos-x86_64";

  const cards: Array<{
    key: string;
    pkg: ReleaseAsset;
    isMac?: boolean;
    isRecommended: boolean;
    showRecommendedBadge: boolean;
  }> = [];

  if (activeMacPkg) {
    cards.push({
      key: "macos",
      pkg: activeMacPkg,
      isMac: Boolean(macArm && macIntel),
      isRecommended: isMacDetected,
      showRecommendedBadge: isMacDetected,
    });
  }
  if (winPkg) {
    cards.push({
      key: winPkg.id,
      pkg: winPkg,
      isRecommended: detectedPlatform === winPkg.id,
      showRecommendedBadge: detectedPlatform === winPkg.id,
    });
  }
  if (linuxPkg) {
    cards.push({
      key: linuxPkg.id,
      pkg: linuxPkg,
      isRecommended: detectedPlatform === linuxPkg.id,
      showRecommendedBadge: detectedPlatform === linuxPkg.id,
    });
  }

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
      className="border-b border-zinc-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#090c13] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <Reveal>
          <div className="flex flex-col justify-between gap-4 md:flex-row md:items-end">
            <div className="max-w-xl">
              <span className="inline-flex items-center gap-2 font-mono text-[11px] font-medium uppercase tracking-[0.14em] text-[#0066d6] dark:text-sky-400">
                <span className="inline-block h-1.5 w-1.5 rounded-full bg-[#007aff] dark:bg-sky-400" />
                {copy.kickerPrefix} · {release.tag}
              </span>
              <h2 className="mt-3 text-3xl font-semibold tracking-[-0.03em] text-zinc-950 dark:text-white sm:text-[38px]">
                {copy.title}
              </h2>
              <p className="mt-3 text-[15px] text-zinc-600 dark:text-zinc-400">
                {release.source === "fallback" ? copy.subtitleFallback : copy.subtitleLive}{" "}
                <a
                  href={release.source === "fallback" ? RELEASES_URL : release.releaseUrl}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="font-mono font-medium text-zinc-900 underline decoration-zinc-300 underline-offset-4 hover:text-[#0066d6] dark:text-zinc-100 dark:decoration-zinc-700 dark:hover:text-sky-400"
                >
                  GitHub Releases{release.source === "github" ? ` (${release.tag})` : ""}
                </a>
                {publishDate ? ` · ${publishDate}` : ""}
                {copy.subtitleSuffix}
              </p>
            </div>

            <a
              href={RELEASES_URL}
              target="_blank"
              rel="noopener noreferrer"
              className="inline-flex shrink-0 items-center gap-1.5 self-start rounded-xl border border-zinc-900/12 bg-white px-4 py-2 text-xs font-medium text-zinc-700 transition hover:border-zinc-900/25 hover:text-zinc-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/25 dark:hover:text-white md:self-auto"
            >
              <span>{copy.allReleases}</span>
              <ExternalLink className="h-3.5 w-3.5 text-zinc-400" />
            </a>
          </div>
        </Reveal>

        {release.unverifiedTag ? (
          <p
            role="status"
            className="mt-6 rounded-xl border border-sky-500/20 bg-sky-500/[0.06] px-4 py-2.5 text-xs text-zinc-600 dark:border-sky-400/20 dark:text-zinc-300"
          >
            {copy.unverifiedPrefix}{" "}
            <span className="font-mono font-medium">{release.unverifiedTag}</span>
            {copy.unverifiedMid}{" "}
            <a
              href={`${RELEASES_URL}/tag/${encodeURIComponent(release.unverifiedTag)}`}
              target="_blank"
              rel="noopener noreferrer"
              className="font-medium text-[#0066d6] underline underline-offset-4 dark:text-sky-300"
            >
              {copy.unverifiedAction}
            </a>
          </p>
        ) : null}

        {cards.length === 0 ? (
          <p className="mt-10 text-center text-sm text-zinc-500 dark:text-zinc-400">
            {copy.emptyState}
          </p>
        ) : null}

        <Stagger stagger={0.08} amount={0.05} className="mt-10 grid gap-5 md:grid-cols-3">
          {cards.map(({ key, pkg, isMac, isRecommended, showRecommendedBadge }) => {
            const icon = PLATFORM_ICONS[pkg.id];
            const isShaCopied = copiedKey === pkg.id;
            const mirrors = getDownloadMirrors(pkg, release.tag);

            return (
              <motion.div
                key={key}
                variants={fadeUp}
                whileHover={{ y: -2 }}
                transition={{ y: { type: "spring", stiffness: 320, damping: 24 } }}
                className={`surface-card relative flex flex-col justify-between overflow-hidden rounded-2xl p-6 ${
                  isRecommended ? "ring-1 ring-[#007aff]/45 dark:ring-sky-400/45" : ""
                }`}
              >
                <div>
                  <div className="flex items-center justify-between gap-2">
                    <div className="flex h-11 w-11 items-center justify-center rounded-xl border border-zinc-900/[0.08] bg-zinc-50 p-2 dark:border-white/[0.08] dark:bg-white/[0.05]">
                      <Image
                        src={icon.src}
                        alt={icon.alt}
                        width={26}
                        height={26}
                        className={`h-[26px] w-[26px] object-contain ${icon.invertDark ? "dark:invert" : ""}`}
                      />
                    </div>
                    <div className="flex items-center gap-1.5">
                      {showRecommendedBadge ? (
                        <span className="rounded-full bg-sky-500/12 px-2 py-0.5 text-[10.5px] font-medium text-[#0066d6] dark:text-sky-300">
                          {copy.recommended}
                        </span>
                      ) : null}
                      <span className="rounded-md bg-zinc-100 px-2 py-0.5 font-mono text-[10.5px] text-zinc-600 dark:bg-white/[0.06] dark:text-zinc-400">
                        {pkg.badge}
                      </span>
                    </div>
                  </div>

                  <div className="mt-4 flex items-center justify-between gap-3">
                    <h3 className="text-lg font-semibold tracking-tight text-zinc-950 dark:text-white">
                      {pkg.osLabel}
                    </h3>

                    {isMac ? (
                      <div
                        className="inline-flex rounded-lg border border-zinc-900/[0.08] bg-zinc-100/80 p-0.5 dark:border-white/[0.08] dark:bg-white/[0.04]"
                        role="tablist"
                        aria-label={copy.archTabAria}
                      >
                        {(
                          [
                            { id: "macos-arm64", label: "Apple Silicon" },
                            { id: "macos-x86_64", label: "Intel" },
                          ] as const
                        ).map((opt) => {
                          const active = activeMacArch === opt.id;
                          return (
                            <button
                              key={opt.id}
                              type="button"
                              role="tab"
                              aria-selected={active}
                              onClick={() => setSelectedMacArch(opt.id)}
                              className={`relative whitespace-nowrap rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                                active
                                  ? "text-zinc-950 dark:text-white"
                                  : "text-zinc-500 hover:text-zinc-800 dark:text-zinc-400 dark:hover:text-zinc-200"
                              }`}
                            >
                              {active ? (
                                <motion.span
                                  layoutId="mac-arch-pill"
                                  className="absolute inset-0 rounded-md bg-white shadow-2xs ring-1 ring-zinc-900/[0.06] dark:bg-white/[0.1] dark:ring-white/[0.08]"
                                  transition={{ type: "spring", stiffness: 420, damping: 34 }}
                                />
                              ) : null}
                              <span className="relative">{opt.label}</span>
                            </button>
                          );
                        })}
                      </div>
                    ) : null}
                  </div>

                  <AnimatePresence mode="wait" initial={false}>
                    <motion.p
                      key={pkg.id}
                      initial={{ opacity: 0, y: 2 }}
                      animate={{ opacity: 1, y: 0 }}
                      exit={{ opacity: 0, y: -2 }}
                      transition={{ duration: 0.16 }}
                      className="mt-1 text-xs font-medium text-zinc-500 dark:text-zinc-400"
                    >
                      {pkg.archLabel}
                      {pkg.sizeLabel ? ` · ${pkg.sizeLabel}` : ""}
                    </motion.p>
                  </AnimatePresence>

                  <p className="mt-3 text-xs leading-relaxed text-zinc-500 dark:text-zinc-400">
                    {pkg.installNote}
                  </p>
                </div>

                <div className="mt-6 space-y-2.5">
                  <a
                    href={pkg.url}
                    className={`flex w-full items-center justify-center gap-2 rounded-xl px-4 py-2.5 text-xs font-medium transition ${
                      isRecommended
                        ? "bg-[#007aff] text-white shadow-xs hover:bg-[#005fcc] dark:bg-[#0a84ff] dark:hover:bg-[#2994ff]"
                        : "bg-zinc-900 text-white hover:bg-zinc-800 dark:bg-white dark:text-zinc-950 dark:hover:bg-zinc-200"
                    }`}
                  >
                    <Download className="h-3.5 w-3.5" />
                    <span>{isMac ? copy.downloadMac(activeMacArch) : copy.downloadOther}</span>
                  </a>

                  {mirrors.length > 0 ? (
                    <details className="rounded-lg border border-zinc-900/[0.06] bg-zinc-50/70 px-2.5 py-1.5 text-[11px] text-zinc-500 dark:border-white/[0.06] dark:bg-white/[0.02] dark:text-zinc-400">
                      <summary className="cursor-pointer select-none transition hover:text-zinc-800 dark:hover:text-zinc-200">
                        {copy.mirrorSummary}
                      </summary>
                      <div className="mt-1.5 flex flex-wrap gap-3">
                        {mirrors.map((mirror) => (
                          <a
                            key={mirror.host}
                            href={mirror.url}
                            className="font-mono text-[#0066d6] underline underline-offset-4 dark:text-sky-300"
                          >
                            {mirror.host}
                          </a>
                        ))}
                      </div>
                      <p className="mt-1 text-[10.5px] text-zinc-400 dark:text-zinc-500">
                        {copy.mirrorNote}
                      </p>
                    </details>
                  ) : null}

                  {pkg.sha256 ? (
                    <div className="flex items-center justify-between gap-1.5 rounded-lg border border-zinc-900/[0.07] bg-zinc-50 px-2.5 py-1.5 dark:border-white/[0.07] dark:bg-white/[0.025]">
                      <div className="flex min-w-0 items-center gap-1.5">
                        <span className="shrink-0 font-mono text-[9.5px] uppercase text-zinc-400">SHA256</span>
                        <code
                          className="truncate font-mono text-[10.5px] text-zinc-600 dark:text-zinc-400"
                          title={pkg.sha256}
                        >
                          {pkg.sha256}
                        </code>
                      </div>
                      <button
                        type="button"
                        onClick={() => copyText(pkg.id, pkg.sha256!)}
                        aria-label={copy.copyShaAria(pkg.fileName)}
                        className="inline-flex shrink-0 items-center gap-1 rounded px-1.5 py-0.5 text-[10.5px] font-medium text-zinc-600 transition hover:bg-zinc-200/70 hover:text-zinc-950 dark:text-zinc-400 dark:hover:bg-white/10 dark:hover:text-white"
                      >
                        {isShaCopied ? (
                          <Check className="h-2.5 w-2.5 text-emerald-500" />
                        ) : (
                          <Copy className="h-2.5 w-2.5" />
                        )}
                        <span>{isShaCopied ? copy.copied : copy.copy}</span>
                      </button>
                    </div>
                  ) : null}

                  <div className="text-[11px] text-zinc-400 dark:text-zinc-500">{pkg.updateNote}</div>
                </div>
              </motion.div>
            );
          })}
        </Stagger>
      </div>
    </section>
  );
}
