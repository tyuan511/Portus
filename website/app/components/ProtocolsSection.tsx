"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import {
  ArrowLeftRight,
  Check,
  ChevronLeft,
  ChevronRight,
  Container,
  Cpu,
  FolderSync,
  Radio,
  Server,
  Terminal,
  Wifi,
  type LucideIcon,
} from "lucide-react";
import {
  PROTOCOL_CATEGORIES,
  PROTOCOLS,
  type ProtocolCategory,
  type ProtocolEngine,
} from "../data/portus";
import { SELECT_PROTOCOL_EVENT } from "./CommandPalette";
import { EASE, SectionHeading } from "./motion/primitives";

const SIZE = 540;
const C = SIZE / 2;
const RADIUS = 202;
const CORE_R = 68;
const NODE_R = 32;

const PROTOCOL_ICONS: Record<string, LucideIcon> = {
  ssh: Server,
  mosh: Wifi,
  telnet: Radio,
  serial: Cpu,
  sftp: FolderSync,
  docker: Container,
  tunnels: ArrowLeftRight,
  "local-mcp": Terminal,
};

function polar(angleDeg: number, r: number) {
  const a = (angleDeg * Math.PI) / 180;
  return { x: C + r * Math.cos(a), y: C + r * Math.sin(a) };
}

function matchesCategory(engine: ProtocolEngine, category: ProtocolCategory) {
  return category === "全部" || engine.category === category;
}

export function ProtocolsSection() {
  const [category, setCategory] = useState<ProtocolCategory>("全部");
  const [selected, setSelected] = useState<string>(PROTOCOLS[0].id);
  const [hovered, setHovered] = useState<string | null>(null);
  const rootRef = useRef<HTMLDivElement>(null);
  const hubRef = useRef<SVGSVGElement>(null);
  const hubInView = useInView(hubRef, { amount: 0.3 });
  const reduce = useReducedMotion();

  const filtered = useMemo(
    () => PROTOCOLS.filter((d) => matchesCategory(d, category)),
    [category],
  );

  const activeId = hovered ?? selected;
  const active = PROTOCOLS.find((d) => d.id === activeId) ?? PROTOCOLS[0];
  const activeIndex = PROTOCOLS.findIndex((d) => d.id === active.id);
  const ActiveIcon = PROTOCOL_ICONS[active.id] ?? Terminal;

  const select = useCallback((id: string) => setSelected(id), []);

  const changeCategory = (next: ProtocolCategory) => {
    setCategory(next);
    const stillVisible = PROTOCOLS.some((d) => d.id === selected && matchesCategory(d, next));
    if (!stillVisible) {
      const first = PROTOCOLS.find((d) => matchesCategory(d, next));
      if (first) setSelected(first.id);
    }
  };

  useEffect(() => {
    function onSelect(e: Event) {
      const detail = (e as CustomEvent<{ id?: string }>).detail;
      if (!detail?.id) return;
      const found = PROTOCOLS.find((d) => d.id === detail.id);
      if (!found) return;
      setCategory("全部");
      setSelected(found.id);
    }
    window.addEventListener(SELECT_PROTOCOL_EVENT, onSelect);
    return () => window.removeEventListener(SELECT_PROTOCOL_EVENT, onSelect);
  }, []);

  useEffect(() => {
    if (!hubInView || hovered) return;
    const id = window.setInterval(() => {
      if (document.hidden) return;
      setSelected((prev) => {
        const idx = filtered.findIndex((d) => d.id === prev);
        const next = filtered[(idx + 1) % filtered.length];
        return next ? next.id : prev;
      });
    }, 3200);
    return () => clearInterval(id);
  }, [hubInView, hovered, filtered]);

  const step = (dir: 1 | -1) => {
    const idx = filtered.findIndex((d) => d.id === active.id);
    const next = filtered[(idx + dir + filtered.length) % filtered.length];
    if (next) setSelected(next.id);
  };

  const n = PROTOCOLS.length;

  return (
    <section
      id="protocols"
      ref={rootRef}
      className="relative overflow-hidden border-b border-zinc-900/[0.06] bg-white py-20 dark:border-white/[0.06] dark:bg-[#090c13] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
        <div className="flex flex-col justify-between gap-6 lg:flex-row lg:items-end">
          <SectionHeading
            kicker="Built-in Native Engines"
            title={
              <>
                多协议与工作区引擎，<span className="text-zinc-400 dark:text-zinc-500">开箱即连</span>
              </>
            }
            desc="从异步 SSH 跳板机到 SFTP 四路并发、Docker 日志流与串口 Console，全部静态编译进单个二进制。"
          />
          <div className="flex flex-wrap gap-1 rounded-xl border border-zinc-900/[0.08] bg-white p-1 dark:border-white/[0.08] dark:bg-white/[0.03] lg:shrink-0">
            {(["全部", ...PROTOCOL_CATEGORIES] as ProtocolCategory[]).map((c) => {
              const isActive = c === category;
              const count =
                c === "全部" ? PROTOCOLS.length : PROTOCOLS.filter((d) => d.category === c).length;
              return (
                <button
                  key={c}
                  type="button"
                  onClick={() => changeCategory(c)}
                  aria-pressed={isActive}
                  className={`relative whitespace-nowrap rounded-lg px-2.5 py-1.5 text-xs font-medium transition-colors ${
                    isActive
                      ? "text-white"
                      : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-white"
                  }`}
                >
                  {isActive ? (
                    <motion.span
                      layoutId="protocol-category"
                      className="absolute inset-0 rounded-lg bg-[#007aff] dark:bg-[#0a84ff]"
                      transition={{ type: "spring", stiffness: 420, damping: 34 }}
                    />
                  ) : null}
                  <span className="relative">
                    {c}
                    <span
                      className={`ml-1 font-mono text-[10px] ${
                        isActive ? "opacity-80" : "text-zinc-400 dark:text-zinc-500"
                      }`}
                    >
                      {count}
                    </span>
                  </span>
                </button>
              );
            })}
          </div>
        </div>

        {/* Desktop Hub Constellation */}
        <div className="mt-10 hidden gap-8 lg:grid lg:grid-cols-12 lg:items-center">
          <div className="relative lg:col-span-7">
            <svg
              ref={hubRef}
              viewBox={`0 0 ${SIZE} ${SIZE}`}
              className="mx-auto w-full max-w-[520px]"
              role="group"
              aria-label="Portus 协议与引擎星环"
              onMouseLeave={() => setHovered(null)}
            >
              <defs>
                <radialGradient id="pt-hub-core" cx="35%" cy="28%" r="80%">
                  <stop offset="0%" stopColor="#ffffff" />
                  <stop offset="100%" stopColor="#eff6ff" />
                </radialGradient>
                <radialGradient id="pt-hub-core-dark" cx="35%" cy="28%" r="80%">
                  <stop offset="0%" stopColor="#141c2b" />
                  <stop offset="100%" stopColor="#0b223a" />
                </radialGradient>
                <filter id="pt-hub-glow" x="-50%" y="-50%" width="200%" height="200%">
                  <feGaussianBlur stdDeviation="16" />
                </filter>
              </defs>

              {/* Subtle orbital reference rings */}
              <circle
                cx={C}
                cy={C}
                r={RADIUS}
                fill="none"
                className="stroke-zinc-900/[0.05] dark:stroke-white/[0.05]"
                strokeWidth={1}
              />
              <circle
                cx={C}
                cy={C}
                r={136}
                fill="none"
                className="stroke-zinc-900/[0.04] dark:stroke-white/[0.04]"
                strokeWidth={1}
                strokeDasharray="2 6"
              />
              <circle
                cx={C}
                cy={C}
                r={CORE_R + 26}
                className="fill-sky-500/12 dark:fill-sky-400/14"
                filter="url(#pt-hub-glow)"
              />

              {/* Spokes */}
              {PROTOCOLS.map((engine, i) => {
                const angle = -90 + (i * 360) / n;
                const s = polar(angle, CORE_R + 12);
                const e = polar(angle, RADIUS - NODE_R - 6);
                const isActive = engine.id === active.id;
                const dim = !matchesCategory(engine, category);
                return (
                  <g key={engine.id}>
                    <motion.line
                      x1={s.x}
                      y1={s.y}
                      x2={e.x}
                      y2={e.y}
                      className={
                        isActive
                          ? "stroke-[#007aff]/85 dark:stroke-sky-400/85"
                          : "stroke-zinc-900/12 dark:stroke-white/12"
                      }
                      strokeWidth={isActive ? 1.6 : 1}
                      strokeDasharray={isActive ? "3 6" : undefined}
                      strokeLinecap="round"
                      initial={false}
                      animate={{
                        strokeDashoffset: isActive && !reduce ? [0, -36] : 0,
                        opacity: dim ? 0.18 : 1,
                      }}
                      transition={{
                        strokeDashoffset: { duration: 1.5, repeat: Infinity, ease: "linear" },
                        opacity: { duration: 0.35 },
                      }}
                    />
                    {isActive && !reduce ? (
                      <motion.circle
                        r={2.8}
                        className="fill-[#007aff] dark:fill-sky-400"
                        animate={{ cx: [s.x, e.x], cy: [s.y, e.y], opacity: [0, 1, 1, 0] }}
                        transition={{ duration: 1.5, repeat: Infinity, ease: "easeInOut" }}
                      />
                    ) : null}
                  </g>
                );
              })}

              {/* Core */}
              <g>
                <circle
                  cx={C}
                  cy={C}
                  r={CORE_R}
                  fill="url(#pt-hub-core)"
                  className="stroke-sky-600/25 dark:hidden"
                  strokeWidth={1.2}
                />
                <circle
                  cx={C}
                  cy={C}
                  r={CORE_R}
                  fill="url(#pt-hub-core-dark)"
                  className="hidden stroke-sky-400/35 dark:block"
                  strokeWidth={1.2}
                />
                <motion.circle
                  cx={C}
                  cy={C}
                  r={CORE_R + 9}
                  fill="none"
                  strokeDasharray="2 9"
                  className="stroke-sky-600/35 dark:stroke-sky-400/35"
                  animate={{ rotate: reduce ? 0 : 360 }}
                  transition={{ duration: 54, repeat: Infinity, ease: "linear" }}
                  style={{ transformOrigin: `${C}px ${C}px` }}
                />
                <image href="/images/logo.png" x={C - 20} y={C - 38} width={40} height={40} />
                <AnimatePresence mode="popLayout" initial={false}>
                  <motion.text
                    key={active.id + "-name"}
                    x={C}
                    y={C + 22}
                    textAnchor="middle"
                    fontSize={13.5}
                    fontWeight={600}
                    className="fill-zinc-950 dark:fill-white"
                    initial={reduce ? false : { opacity: 0, y: 5 }}
                    animate={{ opacity: 1, y: 0 }}
                    exit={{ opacity: 0, y: -5 }}
                    transition={{ duration: 0.22 }}
                  >
                    {active.short}
                  </motion.text>
                </AnimatePresence>
                <text x={C} y={C + 38} textAnchor="middle" fontSize={10} className="fill-zinc-500 dark:fill-zinc-400">
                  {active.protocols[0]}
                </text>
              </g>

              {/* Nodes */}
              {PROTOCOLS.map((engine, i) => {
                const angle = -90 + (i * 360) / n;
                const p = polar(angle, RADIUS);
                const isActive = engine.id === active.id;
                const dim = !matchesCategory(engine, category);
                const NodeIcon = PROTOCOL_ICONS[engine.id] ?? Terminal;
                return (
                  <g key={engine.id} transform={`translate(${p.x} ${p.y})`}>
                    <motion.g
                      role="button"
                      tabIndex={0}
                      aria-label={`${engine.name}，${engine.badge}`}
                      aria-pressed={engine.id === selected}
                      className="cursor-pointer outline-none"
                      initial={{ scale: 0.7, opacity: 0 }}
                      animate={{ scale: 1, opacity: dim ? 0.2 : 1 }}
                      transition={{
                        type: "spring",
                        stiffness: 260,
                        damping: 20,
                        delay: reduce ? 0 : i * 0.04,
                        opacity: { duration: 0.3, delay: 0 },
                      }}
                      whileHover={{ scale: 1.09 }}
                      onHoverStart={() => setHovered(engine.id)}
                      onFocus={() => setHovered(engine.id)}
                      onBlur={() => setHovered(null)}
                      onClick={() => select(engine.id)}
                      onKeyDown={(e) => {
                        if (e.key === "Enter" || e.key === " ") {
                          e.preventDefault();
                          select(engine.id);
                        }
                      }}
                      style={{ transformBox: "fill-box", transformOrigin: "center" }}
                    >
                      {isActive ? (
                        <motion.circle
                          r={NODE_R + 7}
                          fill="none"
                          className="stroke-[#007aff] dark:stroke-sky-400"
                          strokeWidth={1.2}
                          animate={{ opacity: [0.85, 0], scale: [0.94, 1.28] }}
                          transition={{ duration: 1.8, repeat: Infinity, ease: "easeOut" }}
                          style={{ transformBox: "fill-box", transformOrigin: "center" }}
                        />
                      ) : null}
                      <circle
                        r={NODE_R}
                        strokeWidth={isActive ? 1.8 : 1}
                        className={
                          isActive
                            ? "fill-white stroke-[#007aff] dark:fill-[#111725] dark:stroke-sky-400"
                            : "fill-white stroke-zinc-900/12 dark:fill-[#0e131d] dark:stroke-white/15"
                        }
                      />
                      <foreignObject x={-14} y={-14} width={28} height={28}>
                        <div className="flex h-full w-full items-center justify-center">
                          <NodeIcon
                            className={`h-5 w-5 ${
                              isActive
                                ? "text-[#007aff] dark:text-sky-400"
                                : "text-zinc-600 dark:text-zinc-300"
                            }`}
                          />
                        </div>
                      </foreignObject>
                      <text
                        y={NODE_R + 17}
                        textAnchor="middle"
                        fontSize={11.5}
                        fontWeight={isActive ? 600 : 500}
                        className={isActive ? "fill-zinc-950 dark:fill-white" : "fill-zinc-500 dark:fill-zinc-400"}
                      >
                        {engine.short}
                      </text>
                    </motion.g>
                  </g>
                );
              })}
            </svg>
          </div>

          {/* Inspector Card */}
          <div className="lg:col-span-5">
            <div className="surface-card relative flex min-h-[348px] flex-col justify-between overflow-hidden rounded-2xl p-6">
              <AnimatePresence mode="wait" initial={false}>
                <motion.div
                  key={active.id}
                  initial={{ opacity: 0, x: 10 }}
                  animate={{ opacity: 1, x: 0 }}
                  exit={{ opacity: 0, x: -10 }}
                  transition={{ duration: 0.22, ease: EASE }}
                >
                  <div className="flex items-start gap-3.5">
                    <div className="flex h-12 w-12 shrink-0 items-center justify-center rounded-xl border border-sky-600/20 bg-sky-500/[0.08] text-[#0066d6] dark:border-sky-400/25 dark:bg-sky-400/10 dark:text-sky-300">
                      <ActiveIcon className="h-6 w-6" />
                    </div>
                    <div className="min-w-0">
                      <div className="flex flex-wrap items-center gap-2">
                        <h3 className="text-lg font-semibold tracking-tight text-zinc-950 dark:text-white">
                          {active.name}
                        </h3>
                        <span className="rounded-md bg-zinc-100 px-2 py-0.5 text-[11px] font-medium text-zinc-600 dark:bg-white/[0.07] dark:text-zinc-300">
                          {active.badge}
                        </span>
                      </div>
                      <div className="mt-1.5 flex flex-wrap gap-1.5">
                        {active.protocols.map((proto) => (
                          <span
                            key={proto}
                            className="rounded-md border border-sky-600/20 bg-sky-500/[0.08] px-2 py-0.5 font-mono text-[10.5px] font-medium text-[#0066d6] dark:border-sky-400/20 dark:text-sky-300"
                          >
                            {proto}
                          </span>
                        ))}
                      </div>
                    </div>
                  </div>

                  <ul className="mt-6 space-y-2.5">
                    {active.capabilities.map((cap, i) => (
                      <motion.li
                        key={cap}
                        initial={{ opacity: 0, x: 6 }}
                        animate={{ opacity: 1, x: 0 }}
                        transition={{ delay: 0.05 + i * 0.04, duration: 0.25 }}
                        className="flex items-start gap-2.5 text-[13.5px] text-zinc-700 dark:text-zinc-300"
                      >
                        <Check className="mt-0.5 h-4 w-4 shrink-0 text-[#007aff] dark:text-sky-400" />
                        <span>{cap}</span>
                      </motion.li>
                    ))}
                  </ul>
                </motion.div>
              </AnimatePresence>

              <div className="mt-6 flex items-center justify-between border-t border-zinc-900/[0.07] pt-4 dark:border-white/[0.07]">
                <span className="font-mono text-xs text-zinc-400 dark:text-zinc-500">
                  {String(activeIndex + 1).padStart(2, "0")} / {String(n).padStart(2, "0")}
                </span>
                <div className="flex gap-1.5">
                  <button
                    type="button"
                    onClick={() => step(-1)}
                    aria-label="上一个模块"
                    className="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10 dark:hover:text-white"
                  >
                    <ChevronLeft className="h-4 w-4" />
                  </button>
                  <button
                    type="button"
                    onClick={() => step(1)}
                    aria-label="下一个模块"
                    className="flex h-8 w-8 items-center justify-center rounded-lg border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10 dark:hover:text-white"
                  >
                    <ChevronRight className="h-4 w-4" />
                  </button>
                </div>
              </div>
            </div>

            <p className="mt-3 text-xs leading-relaxed text-zinc-500 dark:text-zinc-500">
              内置异步 russh 引擎、256 KiB 四路并发 SFTP 与有界 Tokio 工作池；使用 Mosh 时协同本机可执行 mosh 客户端。
            </p>
          </div>
        </div>

        {/* Mobile / Tablet compact grid */}
        <div className="mt-8 grid gap-3 sm:grid-cols-2 lg:hidden">
          {filtered.map((engine) => {
            const Icon = PROTOCOL_ICONS[engine.id] ?? Terminal;
            return (
              <div key={engine.id} className="surface-card flex flex-col justify-between rounded-2xl p-4">
                <div className="flex items-center gap-3">
                  <div className="flex h-9 w-9 shrink-0 items-center justify-center rounded-lg border border-sky-600/20 bg-sky-500/[0.08] text-[#0066d6] dark:border-sky-400/20 dark:text-sky-300">
                    <Icon className="h-4 w-4" />
                  </div>
                  <div>
                    <h3 className="text-sm font-semibold text-zinc-950 dark:text-white">{engine.name}</h3>
                    <span className="text-[11px] text-zinc-500 dark:text-zinc-400">
                      {engine.badge} · {engine.protocols.join(" / ")}
                    </span>
                  </div>
                </div>
                <p className="mt-3 text-xs leading-relaxed text-zinc-600 dark:text-zinc-400">
                  {engine.capabilities[0]}；{engine.capabilities[1]}。
                </p>
              </div>
            );
          })}
        </div>
      </div>
    </section>
  );
}
