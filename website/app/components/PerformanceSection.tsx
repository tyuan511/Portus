"use client";

import { useRef } from "react";
import { motion, useInView } from "motion/react";
import { ArrowUpRight, Gauge, HardDrive, MemoryStick } from "lucide-react";
import { getBenchmarks, SITE_COPY } from "../data/i18n";
import {
  PERF_STATS,
  REPO_URL,
  getHeadlineSizeMiB,
  type LatestReleaseData,
} from "../data/portus";
import { useLocale } from "./LocaleContext";
import { SectionHeading, Stagger, fadeUp, useCountUp } from "./motion/primitives";
import { SizeRace } from "./performance/SizeRace";

function MetricTile({
  icon,
  label,
  value,
  decimals = 0,
  prefix,
  unit,
  badge,
  detail,
}: {
  icon: React.ReactNode;
  label: string;
  value: number;
  decimals?: number;
  prefix?: string;
  unit: string;
  badge: string;
  detail: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.3 });
  const animated = useCountUp(value, inView, { duration: 1.3, decimals });

  return (
    <div
      ref={ref}
      className="flex flex-col justify-between rounded-2xl border border-white/[0.08] bg-white/[0.025] p-5"
    >
      <div className="flex items-center justify-between text-xs">
        <span className="inline-flex items-center gap-2 font-medium text-zinc-300">
          {icon}
          {label}
        </span>
        <span className="rounded-md bg-sky-400/12 px-2 py-0.5 font-mono text-[10.5px] font-medium text-sky-300">
          {badge}
        </span>
      </div>
      <div className="mt-4 flex items-baseline gap-1 font-mono text-3xl font-semibold tracking-tight tabular-nums text-white sm:text-[34px]">
        {prefix ? <span className="text-xl font-normal text-zinc-400">{prefix}</span> : null}
        <span>{decimals > 0 ? animated.toFixed(decimals) : animated}</span>
        <span className="text-sm font-medium text-zinc-400">{unit}</span>
      </div>
      <p className="mt-2.5 text-xs leading-relaxed text-zinc-400">{detail}</p>
    </div>
  );
}

export function PerformanceSection({ release }: { release: LatestReleaseData }) {
  const locale = useLocale();
  const copy = SITE_COPY[locale].performance;
  const benchmarks = getBenchmarks(locale);
  const sizeMiB = getHeadlineSizeMiB(release);

  return (
    <section
      id="performance"
      className="relative border-b border-zinc-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#090c13] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="relative overflow-hidden rounded-[28px] border border-zinc-900/12 bg-[#0b0f17] p-6 text-zinc-100 shadow-mac-window dark:border-white/[0.09] dark:bg-[#0b0f17] sm:p-10">
          <div
            aria-hidden
            className="pointer-events-none absolute -top-36 right-[12%] h-[340px] w-[480px] rounded-full bg-[radial-gradient(closest-side,rgba(56,189,248,0.16),transparent_72%)] blur-2xl"
          />

          <div className="relative flex flex-col justify-between gap-4 md:flex-row md:items-end">
            <SectionHeading
              dark
              kicker={copy.kicker}
              title={
                <>
                  {copy.titleLead}
                  <span className="text-zinc-400">{copy.titleMuted}</span>
                </>
              }
              desc={copy.desc}
            />
            <div className="flex flex-wrap gap-1.5 font-mono text-[11px] text-zinc-400">
              {copy.chips.map((tag) => (
                <span
                  key={tag}
                  className="rounded-md border border-white/[0.09] bg-white/[0.03] px-2.5 py-1"
                >
                  {tag}
                </span>
              ))}
            </div>
          </div>

          <Stagger stagger={0.08} amount={0.05} className="relative mt-8 space-y-5">
            <motion.div variants={fadeUp}>
              <SizeRace release={release} />
            </motion.div>

            {/* Real 16 MiB PTY Grid & SSH A/B Benchmarks */}
            <motion.div
              variants={fadeUp}
              className="rounded-2xl border border-white/[0.08] bg-white/[0.025] p-6 sm:p-7"
            >
              <div className="flex flex-wrap items-end justify-between gap-4">
                <div>
                  <h3 className="text-lg font-semibold tracking-tight text-white">
                    {copy.benchTitle}
                  </h3>
                  <p className="mt-1 text-xs text-zinc-400">
                    {copy.benchSub}
                  </p>
                </div>
                <a
                  href={`${REPO_URL}/blob/main/benchmarks/pty-grid.md`}
                  target="_blank"
                  rel="noopener noreferrer"
                  className="inline-flex items-center gap-1 font-mono text-[11px] text-sky-400 transition hover:text-sky-300"
                >
                  <span>{copy.benchLink}</span>
                  <ArrowUpRight className="h-3.5 w-3.5" />
                </a>
              </div>

              <div className="mt-6 grid gap-5 lg:grid-cols-3">
                {benchmarks.map((item) => {
                  const baselineText =
                    "baselineTime" in item
                      ? item.baselineTime
                      : item.baselineLabel.replace(/^上游\s*(alacritty_terminal\s*)?/, "");
                  const portusText =
                    "portusTime" in item
                      ? item.portusTime
                      : item.portusLabel.replace(/^Portus\s*/, "");
                  return (
                    <div
                      key={item.title}
                      className="rounded-xl border border-white/[0.07] bg-black/25 p-4"
                    >
                      <div className="flex items-start justify-between gap-2">
                        <span className="text-xs font-medium text-zinc-200">{item.title}</span>
                        <span className="shrink-0 rounded bg-emerald-400/12 px-1.5 py-0.5 font-mono text-[10px] font-medium text-emerald-300">
                          {item.gain}
                        </span>
                      </div>
                      <div className="mt-3.5 space-y-2">
                        <div>
                          <div className="mb-1 flex justify-between font-mono text-[10.5px] text-zinc-500">
                            <span>{copy.upstream}</span>
                            <span>{baselineText}</span>
                          </div>
                          <div className="h-2 w-full overflow-hidden rounded-full bg-white/[0.06]">
                            <div className="h-full w-full rounded-full bg-zinc-600/80" />
                          </div>
                        </div>
                        <div>
                          <div className="mb-1 flex justify-between font-mono text-[10.5px] text-sky-300">
                            <span>Portus</span>
                            <span>{portusText}</span>
                          </div>
                          <div className="h-2 w-full overflow-hidden rounded-full bg-white/[0.06]">
                            <motion.div
                              className="h-full origin-left rounded-full bg-gradient-to-r from-[#0a84ff] to-sky-300"
                              style={{ width: `${item.portusPercent}%` }}
                              initial={{ scaleX: 0 }}
                              whileInView={{ scaleX: 1 }}
                              viewport={{ once: true }}
                              transition={{ duration: 0.9, ease: [0.16, 1, 0.3, 1], delay: 0.15 }}
                            />
                          </div>
                        </div>
                      </div>
                    </div>
                  );
                })}
              </div>
            </motion.div>

            <motion.div variants={fadeUp} className="grid gap-4 md:grid-cols-3">
              <MetricTile
                icon={<MemoryStick className="h-4 w-4 text-sky-400" />}
                label={copy.memLabel}
                value={PERF_STATS.memoryResidentMb}
                decimals={1}
                unit="MB"
                badge={copy.memBadge}
                detail={copy.memDetail}
              />
              <MetricTile
                icon={<HardDrive className="h-4 w-4 text-sky-400" />}
                label={copy.sizeLabel}
                value={sizeMiB}
                decimals={2}
                unit="MiB"
                badge={copy.sizeBadge}
                detail={copy.sizeDetail}
              />
              <MetricTile
                icon={<Gauge className="h-4 w-4 text-sky-400" />}
                label={copy.sshLabel}
                value={PERF_STATS.sshThroughputGainPct}
                decimals={1}
                prefix="-"
                unit="%"
                badge={copy.sshBadge}
                detail={copy.sshDetail}
              />
            </motion.div>
          </Stagger>
        </div>
      </div>
    </section>
  );
}
