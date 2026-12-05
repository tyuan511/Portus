"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import Image from "next/image";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import { ArrowRight, Download } from "lucide-react";
import { getShowcaseTabs, localizeReleaseAsset, SITE_COPY } from "../data/i18n";
import {
  getHeadlineSizeMiB,
  PERF_STATS,
  type LatestReleaseData,
  type ShowcaseHotspot,
} from "../data/portus";
import { useLocale } from "./LocaleContext";
import { useDetectedPlatform } from "./useDetectedPlatform";
import { useCountUp, EASE } from "./motion/primitives";

function StatItem({
  value,
  decimals = 0,
  prefix,
  unit,
  label,
  href,
}: {
  value: number;
  decimals?: number;
  prefix?: string;
  unit: string;
  label: string;
  href: string;
}) {
  const ref = useRef<HTMLAnchorElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.4 });
  const animated = useCountUp(value, inView, { duration: 1.3, decimals });

  return (
    <a
      ref={ref}
      href={href}
      className="group flex flex-col justify-between px-5 py-5 transition-colors hover:bg-zinc-900/[0.02] dark:hover:bg-white/[0.02]"
    >
      <div className="flex items-baseline gap-1 font-mono text-3xl font-semibold tracking-tight tabular-nums text-zinc-950 dark:text-white sm:text-[34px]">
        {prefix ? <span className="text-xl font-normal text-zinc-400">{prefix}</span> : null}
        <span>{decimals > 0 ? animated.toFixed(decimals) : animated}</span>
        <span className="ml-0.5 text-sm font-medium text-zinc-400 dark:text-zinc-500">{unit}</span>
      </div>
      <div className="mt-1.5 flex items-center justify-between text-xs text-zinc-500 dark:text-zinc-400">
        <span>{label}</span>
        <ArrowRight className="h-3.5 w-3.5 text-zinc-300 transition-transform group-hover:translate-x-0.5 group-hover:text-[#0066d6] dark:text-zinc-600 dark:group-hover:text-sky-400" />
      </div>
    </a>
  );
}

function Hotspot({ spot, index }: { spot: ShowcaseHotspot; index: number }) {
  const below = spot.y < 18;
  const anchor = spot.x < 22 ? "left-0" : spot.x > 78 ? "right-0" : "left-1/2 -translate-x-1/2";
  return (
    <motion.button
      type="button"
      initial={{ opacity: 0, scale: 0.6 }}
      animate={{ opacity: 1, scale: 1 }}
      transition={{ delay: 0.25 + index * 0.06, type: "spring", stiffness: 320, damping: 22 }}
      style={{ left: `${spot.x}%`, top: `${spot.y}%` }}
      className="group/spot absolute -translate-x-1/2 -translate-y-1/2 outline-none"
      aria-label={spot.label}
    >
      <span className="relative block h-4 w-4">
        <motion.span
          className="absolute inset-0 rounded-full bg-sky-500/45"
          animate={{ scale: [1, 2.3], opacity: [0.85, 0] }}
          transition={{ duration: 2, repeat: Infinity, ease: "easeOut", delay: index * 0.2 }}
        />
        <span className="absolute inset-0 rounded-full border-2 border-white bg-[#007aff] shadow-[0_0_0_3px_rgba(0,122,255,0.22)] dark:border-[#07090e] dark:bg-sky-400" />
      </span>
      <span
        className={`pointer-events-none absolute z-20 w-56 rounded-lg border border-zinc-900/10 bg-zinc-950/92 px-2.5 py-1.5 text-left text-[11px] font-medium leading-snug text-white shadow-lg backdrop-blur opacity-0 transition-opacity duration-200 group-hover/spot:opacity-100 group-focus/spot:opacity-100 dark:border-white/15 dark:bg-zinc-900/95 ${below ? "top-5" : "bottom-5"} ${anchor}`}
      >
        {spot.label}
      </span>
    </motion.button>
  );
}

export function HeroSection({ release }: { release: LatestReleaseData }) {
  const locale = useLocale();
  const copy = SITE_COPY[locale].hero;
  const showcaseTabs = useMemo(() => getShowcaseTabs(locale), [locale]);
  const detectedPlatform = useDetectedPlatform();
  const reduce = useReducedMotion();

  const sizeMiB = useMemo(() => getHeadlineSizeMiB(release), [release]);
  const sizeRounded = Math.max(1, Math.round(sizeMiB));

  const phrases = useMemo(() => copy.phrases(sizeRounded), [copy, sizeRounded]);
  const [phraseIndex, setPhraseIndex] = useState(0);
  const [active, setActive] = useState(0);
  const [visited, setVisited] = useState<Set<number>>(() => new Set([0]));
  const [hovering, setHovering] = useState(false);
  const showcaseRef = useRef<HTMLDivElement>(null);
  const showcaseInView = useInView(showcaseRef, { amount: 0.25 });

  useEffect(() => {
    if (reduce) return;
    const id = window.setInterval(() => setPhraseIndex((i) => (i + 1) % phrases.length), 3600);
    return () => clearInterval(id);
  }, [reduce, phrases.length]);

  const goTo = useCallback((index: number) => {
    setActive(index);
    setVisited((prev) => {
      if (prev.has(index)) return prev;
      const next = new Set(prev);
      next.add(index);
      return next;
    });
  }, []);

  useEffect(() => {
    if (reduce || hovering || !showcaseInView) return;
    const id = window.setInterval(() => {
      if (document.hidden) return;
      setActive((i) => {
        const next = (i + 1) % showcaseTabs.length;
        setVisited((prev) => (prev.has(next) ? prev : new Set(prev).add(next)));
        return next;
      });
    }, 6500);
    return () => clearInterval(id);
  }, [reduce, hovering, showcaseInView, showcaseTabs.length]);

  const phrase = phrases[phraseIndex];
  const tab = showcaseTabs[active] ?? showcaseTabs[0];
  const progressKey = useMemo(() => `${active}-${hovering ? "pause" : "run"}`, [active, hovering]);
  const rawPrimaryAsset = release.assets.find((item) => item.id === detectedPlatform);
  const primaryAsset = rawPrimaryAsset ? localizeReleaseAsset(rawPrimaryAsset, locale) : undefined;

  return (
    <section
      id="top"
      className="relative overflow-hidden border-b border-zinc-900/[0.06] bg-[#fafafa] dark:border-white/[0.06] dark:bg-[#07090e]"
    >
      {/* Subtle precision grid & single overhead spotlight */}
      <div className="grid-lines pointer-events-none absolute inset-0" />
      <div
        aria-hidden
        className="pointer-events-none absolute -top-52 left-1/2 h-[440px] w-[780px] -translate-x-1/2 rounded-full bg-[radial-gradient(closest-side,rgba(0,122,255,0.12),transparent_72%)] blur-2xl dark:bg-[radial-gradient(closest-side,rgba(56,189,248,0.14),transparent_72%)]"
      />

      <div className="relative mx-auto max-w-6xl px-4 pt-14 pb-16 sm:px-6 sm:pt-20 sm:pb-20 lg:px-8">
        <div className="mx-auto max-w-3xl text-center">
          <motion.div
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.65, ease: EASE }}
          >
            <a
              href={release.releaseUrl}
              target="_blank"
              rel="noopener noreferrer"
              className="group inline-flex items-center gap-2 rounded-full border border-zinc-900/[0.09] bg-white/90 px-3.5 py-1 text-xs font-medium text-zinc-600 shadow-2xs backdrop-blur transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/[0.1] dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white"
            >
              <span className="h-1.5 w-1.5 rounded-full bg-[#007aff] dark:bg-sky-400" />
              <span>
                {release.tag} · {copy.badgeSuffix}
              </span>
              <ArrowRight className="h-3 w-3 text-zinc-400 transition-transform group-hover:translate-x-0.5" />
            </a>
          </motion.div>

          <h1 className="mt-7 text-4xl font-semibold leading-[1.12] tracking-[-0.035em] text-zinc-950 dark:text-white sm:text-5xl lg:text-[56px]">
            <motion.span
              className="block text-balance"
              initial={{ opacity: 0, y: 18 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ duration: 0.75, ease: EASE, delay: 0.06 }}
            >
              {copy.headlinePrefix}
            </motion.span>
            <span className="relative mt-1 block h-[1.18em] overflow-hidden">
              <AnimatePresence mode="popLayout" initial={false}>
                <motion.span
                  key={phrase.id}
                  className="text-gradient-brand block text-balance"
                  initial={reduce ? false : { opacity: 0, y: "65%", filter: "blur(6px)" }}
                  animate={{ opacity: 1, y: "0%", filter: "blur(0px)" }}
                  exit={reduce ? undefined : { opacity: 0, y: "-50%", filter: "blur(6px)" }}
                  transition={{ duration: 0.5, ease: EASE }}
                >
                  {phrase.text}
                </motion.span>
              </AnimatePresence>
            </span>
          </h1>

          <motion.p
            className="mx-auto mt-5 max-w-xl text-[15px] leading-relaxed text-zinc-600 dark:text-zinc-400 sm:text-base"
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.75, ease: EASE, delay: 0.16 }}
          >
            {copy.subtitle}
          </motion.p>

          <motion.div
            className="mt-7 flex flex-col items-center justify-center gap-3 sm:flex-row"
            initial={{ opacity: 0, y: 14 }}
            animate={{ opacity: 1, y: 0 }}
            transition={{ duration: 0.75, ease: EASE, delay: 0.24 }}
          >
            <motion.a
              href={primaryAsset?.url ?? "#download"}
              whileTap={{ scale: 0.98 }}
              className="inline-flex w-full shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-xl bg-[#007aff] px-5 py-2.5 text-sm font-medium text-white shadow-sm transition hover:bg-[#005fcc] dark:bg-[#0a84ff] dark:hover:bg-[#2994ff] sm:w-auto"
            >
              <Download className="h-4 w-4 shrink-0" />
              <span>{primaryAsset?.buttonLabel ?? copy.selectPlatform}</span>
              {primaryAsset?.sizeLabel ? (
                <span className="rounded-md bg-white/15 px-1.5 py-0.5 font-mono text-[11px]">
                  {primaryAsset.sizeLabel}
                </span>
              ) : (
                <span className="rounded-md bg-white/15 px-1.5 py-0.5 font-mono text-[11px]">
                  {release.tag}
                </span>
              )}
            </motion.a>

            <a
              href="#download"
              className="inline-flex w-full shrink-0 items-center justify-center gap-2 whitespace-nowrap rounded-xl border border-zinc-900/12 bg-white px-5 py-2.5 text-sm font-medium text-zinc-700 transition hover:border-zinc-900/25 hover:text-zinc-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-zinc-200 dark:hover:border-white/25 dark:hover:bg-white/[0.07] dark:hover:text-white sm:w-auto"
            >
              {copy.allPackages}
            </a>
          </motion.div>
        </div>

        {/* Unified Real Native Screenshot Showcase with Interactive Hotspots & Captions */}
        <motion.div
          id="showcase"
          ref={showcaseRef}
          initial={{ opacity: 0, y: 24, scale: 0.99 }}
          animate={{ opacity: 1, y: 0, scale: 1 }}
          transition={{ duration: 0.85, ease: EASE, delay: 0.14 }}
          className="relative mt-11 scroll-mt-20 sm:mt-12"
          onMouseEnter={() => setHovering(true)}
          onMouseLeave={() => setHovering(false)}
        >
          <div
            aria-hidden
            className="pointer-events-none absolute -inset-x-10 -top-10 bottom-10 -z-10 rounded-[40px] bg-gradient-to-b from-sky-500/[0.09] via-transparent to-transparent blur-3xl dark:from-sky-400/[0.12]"
          />

          <div className="mb-3 flex flex-wrap items-center justify-between gap-2.5">
            <div
              className="no-scrollbar inline-flex items-center gap-1 overflow-x-auto rounded-xl border border-zinc-900/[0.08] bg-white/85 p-1 backdrop-blur dark:border-white/[0.08] dark:bg-white/[0.03]"
              role="tablist"
              aria-label={copy.tablistAria}
            >
              {showcaseTabs.map((item, i) => {
                const isActive = i === active;
                return (
                  <button
                    key={item.id}
                    type="button"
                    role="tab"
                    aria-selected={isActive}
                    onClick={() => goTo(i)}
                    className={`relative inline-flex whitespace-nowrap items-center gap-2 rounded-lg px-3 py-1.5 text-xs font-medium transition-colors ${
                      isActive
                        ? "text-zinc-950 dark:text-white"
                        : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-zinc-200"
                    }`}
                  >
                    {isActive ? (
                      <motion.span
                        layoutId="hero-view-pill"
                        className="absolute inset-0 rounded-lg bg-zinc-900/[0.06] ring-1 ring-inset ring-zinc-900/[0.08] dark:bg-white/[0.09] dark:ring-white/[0.1]"
                        transition={{ type: "spring", stiffness: 420, damping: 34 }}
                      />
                    ) : null}
                    <span className="relative">{item.shortLabel}</span>
                    {copy.tabBadges[item.id] ? (
                      <span className="relative hidden font-mono text-[10px] text-zinc-400 sm:inline dark:text-zinc-500">
                        {copy.tabBadges[item.id]}
                      </span>
                    ) : null}
                  </button>
                );
              })}
            </div>

            <span className="hidden font-mono text-[11px] text-zinc-400 md:inline dark:text-zinc-500">
              {copy.screenshotHint}
            </span>
          </div>

          <div className="shadow-mac-window relative aspect-[1200/760] overflow-hidden rounded-2xl border border-zinc-900/10 bg-[#f7f7f5] dark:border-white/[0.11] dark:bg-[#141518]">
            <AnimatePresence initial={false}>
              {showcaseTabs.map((item, i) => {
                const isActive = i === active;
                if (!visited.has(i)) return null;
                return (
                  <motion.div
                    key={item.id}
                    className="absolute inset-0"
                    initial={false}
                    animate={{ opacity: isActive ? 1 : 0, scale: isActive ? 1 : 1.012 }}
                    transition={{ duration: 0.45, ease: EASE }}
                    style={{ pointerEvents: isActive ? "auto" : "none" }}
                    aria-hidden={!isActive}
                  >
                    <Image
                      src={item.imageLight}
                      alt={isActive ? item.alt : ""}
                      fill
                      priority={i === 0}
                      sizes="(min-width: 1280px) 1152px, 100vw"
                      className="block object-cover object-left-top dark:hidden"
                    />
                    <Image
                      src={item.imageDark}
                      alt={isActive ? item.alt : ""}
                      fill
                      priority={i === 0}
                      sizes="(min-width: 1280px) 1152px, 100vw"
                      className="hidden object-cover object-left-top dark:block"
                    />
                    {isActive
                      ? item.hotspots.map((spot, k) => <Hotspot key={spot.label} spot={spot} index={k} />)
                      : null}
                  </motion.div>
                );
              })}
            </AnimatePresence>

            {/* Hairline auto-advance indicator */}
            <motion.div
              key={progressKey}
              className="pointer-events-none absolute inset-x-0 bottom-0 h-[2px] origin-left bg-[#007aff]/80 dark:bg-sky-400/80"
              initial={{ scaleX: 0 }}
              animate={{ scaleX: hovering || reduce ? 0 : 1 }}
              transition={{ duration: 6.5, ease: "linear" }}
            />
          </div>

          {/* Caption & slide index */}
          <div className="mt-4 flex flex-col items-start justify-between gap-2 text-xs text-zinc-500 dark:text-zinc-400 sm:flex-row sm:items-center">
            <AnimatePresence mode="wait" initial={false}>
              <motion.p
                key={tab.id}
                initial={{ opacity: 0, y: 4 }}
                animate={{ opacity: 1, y: 0 }}
                exit={{ opacity: 0, y: -4 }}
                transition={{ duration: 0.25 }}
                className="leading-relaxed"
              >
                <span className="mr-2 font-medium text-zinc-800 dark:text-zinc-200">{tab.label}</span>
                {tab.caption}
              </motion.p>
            </AnimatePresence>
            <span className="shrink-0 font-mono text-[11px] text-zinc-400 dark:text-zinc-500">
              {String(active + 1).padStart(2, "0")} / {String(showcaseTabs.length).padStart(2, "0")}
            </span>
          </div>
        </motion.div>

        {/* Clean 4-metric architectural bar — competitor-benchmarked */}
        <motion.div
          initial={{ opacity: 0, y: 16 }}
          animate={{ opacity: 1, y: 0 }}
          transition={{ duration: 0.75, ease: EASE, delay: 0.35 }}
          className="surface-card mt-8 grid divide-y divide-zinc-900/[0.07] overflow-hidden rounded-2xl dark:divide-white/[0.07] sm:grid-cols-2 sm:divide-y-0 lg:grid-cols-4 lg:divide-x"
        >
          <StatItem value={8} unit={copy.stats[0].unit} label={copy.stats[0].label} href="#protocols" />
          <StatItem
            value={sizeMiB}
            decimals={1}
            prefix="≈"
            unit={copy.stats[1].unit}
            label={copy.stats[1].label}
            href="#performance"
          />
          <StatItem
            value={PERF_STATS.memoryResidentMb}
            decimals={1}
            unit={copy.stats[2].unit}
            label={copy.stats[2].label}
            href="#performance"
          />
          <StatItem
            value={PERF_STATS.sshThroughputGainPct}
            decimals={1}
            prefix="-"
            unit={copy.stats[3].unit}
            label={copy.stats[3].label}
            href="#performance"
          />
        </motion.div>
      </div>
    </section>
  );
}
