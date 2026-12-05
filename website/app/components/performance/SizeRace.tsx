"use client";

import { useMemo, useRef, useState } from "react";
import { motion, useInView } from "motion/react";
import { RefreshCw } from "lucide-react";
import { getSizeComparisons, SITE_COPY } from "../../data/i18n";
import {
  estimateDownloadSeconds,
  formatDuration,
  getHeadlineSizeMiB,
  type LatestReleaseData,
} from "../../data/portus";
import { useBandwidth } from "../BandwidthContext";
import { useLocale } from "../LocaleContext";

const MAX_MB = 360;
const PRESET_MBPS = [50, 100, 500];

function scaleDuration(seconds: number) {
  return Math.min(4.2, Math.max(0.55, 0.45 + seconds * 0.08));
}

export function SizeRace({ release }: { release: LatestReleaseData }) {
  const locale = useLocale();
  const copy = SITE_COPY[locale].sizeRace;
  const comparisons = getSizeComparisons(locale);
  const { mbps, setMbps } = useBandwidth();
  const sizeMiB = getHeadlineSizeMiB(release);
  const sizeMb = sizeMiB * 1.048576;
  const [runId, setRunId] = useState(0);
  const ref = useRef<HTMLDivElement>(null);
  useInView(ref, { once: true, amount: 0.3 });

  const rows = useMemo(() => {
    const portusSeconds = estimateDownloadSeconds(sizeMiB, mbps);
    return [
      {
        key: "portus",
        label: "Portus",
        note: copy.portusNote,
        mb: sizeMb,
        text: `${sizeMiB.toFixed(2)} MiB`,
        timeText: formatDuration(portusSeconds),
        seconds: portusSeconds,
        portus: true,
      },
      ...comparisons.slice(1).map((c) => {
        const [lo, hi] = c.rangeMb ?? [1, 1];
        const s1 = estimateDownloadSeconds(lo / 1.048576, mbps);
        const s2 = estimateDownloadSeconds(hi / 1.048576, mbps);
        return {
          key: c.label,
          label: c.label,
          note: c.note,
          mb: hi,
          text: `${lo}–${hi} MB`,
          timeText: `${formatDuration(s1)} – ${formatDuration(s2)}`,
          seconds: s2,
          portus: false,
        };
      }),
    ];
  }, [sizeMiB, sizeMb, mbps, comparisons, copy.portusNote]);

  return (
    <div ref={ref} className="rounded-2xl border border-white/[0.08] bg-white/[0.025] p-6 sm:p-7">
      <div className="flex flex-wrap items-center justify-between gap-4">
        <div>
          <h3 className="text-lg font-semibold tracking-tight text-white">{copy.title}</h3>
          <p className="mt-1 text-xs text-zinc-400">
            {copy.subtitle}
          </p>
        </div>

        <div className="flex flex-wrap items-center gap-2">
          <div className="flex items-center rounded-lg border border-white/[0.09] bg-white/[0.03] p-0.5">
            {PRESET_MBPS.map((v) => (
              <button
                key={v}
                type="button"
                onClick={() => setMbps(v)}
                aria-pressed={mbps === v}
                className={`rounded-md px-2.5 py-1 font-mono text-[11px] transition ${
                  mbps === v
                    ? "bg-sky-500/20 text-sky-300"
                    : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                {v} Mbps
              </button>
            ))}
          </div>
          <button
            type="button"
            onClick={() => setRunId((n) => n + 1)}
            className="inline-flex h-7 items-center gap-1.5 rounded-lg border border-white/[0.09] bg-white/[0.04] px-2.5 text-[11px] font-medium text-zinc-300 transition hover:bg-white/[0.09] hover:text-white"
          >
            <RefreshCw className="h-3 w-3" />
            {copy.replay}
          </button>
        </div>
      </div>

      <div className="mt-6 space-y-4">
        {rows.map((row) => {
          const widthPct = Math.max(2.6, (row.mb / MAX_MB) * 100);
          const duration = scaleDuration(row.seconds);
          return (
            <div key={row.key}>
              <div className="flex items-baseline justify-between gap-3">
                <div className="flex items-baseline gap-2.5">
                  <span className={`text-sm font-medium ${row.portus ? "text-white" : "text-zinc-300"}`}>
                    {row.label}
                  </span>
                  <span className="hidden text-xs text-zinc-500 sm:inline">{row.note}</span>
                </div>
                <span
                  className={`shrink-0 font-mono text-xs tabular-nums ${
                    row.portus ? "text-sky-400" : "text-zinc-400"
                  }`}
                >
                  {row.text} · ≈ {row.timeText}
                </span>
              </div>
              <div className="mt-2 h-2.5 w-full overflow-hidden rounded-full bg-white/[0.06]">
                <motion.div
                  key={`${row.key}-${runId}`}
                  className={`h-full origin-left rounded-full ${
                    row.portus
                      ? "bg-gradient-to-r from-[#0a84ff] to-sky-300"
                      : "bg-zinc-600/75"
                  }`}
                  style={{ width: `${widthPct}%` }}
                  initial={{ scaleX: 0 }}
                  whileInView={{ scaleX: 1 }}
                  viewport={{ once: true }}
                  transition={{ duration, ease: [0.16, 1, 0.3, 1], delay: 0.12 }}
                />
              </div>
            </div>
          );
        })}
      </div>
    </div>
  );
}
