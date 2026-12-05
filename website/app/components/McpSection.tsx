"use client";

import { useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion, useInView, useReducedMotion } from "motion/react";
import { Bot, Check, Copy, Cpu, Lock, Play, Sparkles, User } from "lucide-react";
import { getMcpClients, getMcpTools, SITE_COPY } from "../data/i18n";
import { buildMcpConfig, type McpClient, type McpOs } from "../data/portus";
import { useLocale } from "./LocaleContext";
import { highlight } from "./live/tokenizer";
import { EASE, SectionHeading, Stagger, fadeUp } from "./motion/primitives";

const OS_LABELS: Record<McpOs, string> = { macos: "macOS", windows: "Windows", linux: "Linux" };

function langFor(format: McpClient["format"]) {
  if (format === "toml") return "toml" as const;
  if (format === "shell") return "shell" as const;
  return "json" as const;
}

function Transcript() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].mcp;
  const steps = copy.steps;
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.3 });
  const reduce = useReducedMotion();
  const [shown, setShown] = useState(reduce ? steps.length : 0);
  const [runId, setRunId] = useState(0);

  useEffect(() => {
    if (!inView || reduce) return;
    let i = 0;
    const timers: number[] = [];
    const next = () => {
      i += 1;
      setShown(i);
      if (i < steps.length) timers.push(window.setTimeout(next, i === 1 ? 800 : 950));
    };
    timers.push(
      window.setTimeout(() => {
        i = 0;
        setShown(0);
        timers.push(window.setTimeout(next, 250));
      }, 0),
    );
    return () => timers.forEach(clearTimeout);
  }, [inView, reduce, runId, steps.length]);

  const progress = shown / steps.length;

  return (
    <div
      ref={ref}
      className="flex h-full flex-col overflow-hidden rounded-2xl border border-zinc-900/12 bg-[#0b0f17] text-zinc-100 shadow-card dark:border-white/[0.09]"
    >
      <div className="flex items-center justify-between border-b border-white/[0.08] bg-white/[0.02] px-4 py-2.5">
        <div className="flex items-center gap-2 text-xs font-medium text-zinc-300">
          <Bot className="h-3.5 w-3.5 text-sky-400" />
          {copy.replayHeader}
        </div>
        <button
          type="button"
          onClick={() => setRunId((n) => n + 1)}
          className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/[0.04] px-2 py-1 text-[11px] font-medium text-zinc-300 transition hover:bg-white/10 hover:text-white"
        >
          <Play className="h-3 w-3" />
          {copy.replay}
        </button>
      </div>

      <div className="relative min-h-[330px] px-4 py-4">
        <div className="absolute bottom-4 left-[29px] top-4 w-px bg-white/[0.08]" aria-hidden>
          <motion.div
            className="h-full w-full origin-top bg-sky-400/80"
            initial={{ scaleY: 0 }}
            animate={{ scaleY: progress }}
            transition={{ duration: 0.5, ease: "easeOut" }}
          />
        </div>
        <ol className="space-y-3">
          {steps.slice(0, shown).map((step, i) => (
            <motion.li
              key={`${runId}-${i}`}
              initial={{ opacity: 0, y: 8 }}
              animate={{ opacity: 1, y: 0 }}
              transition={{ duration: 0.3, ease: EASE }}
              className="relative pl-10"
            >
              <span className="absolute left-0 top-0.5 flex h-7 w-7 items-center justify-center rounded-full border border-white/12 bg-[#0b0f17]">
                {step.kind === "tool" ? (
                  <Cpu className="h-3.5 w-3.5 text-sky-400" />
                ) : step.kind === "user" ? (
                  <User className="h-3.5 w-3.5 text-zinc-300" />
                ) : (
                  <Sparkles className="h-3.5 w-3.5 text-sky-300" />
                )}
              </span>
              {step.kind === "tool" ? (
                <div className="rounded-xl border border-white/[0.08] bg-white/[0.03] px-3 py-2">
                  <div className="flex items-center gap-2">
                    <span className="font-mono text-xs font-medium text-sky-300">{step.name}</span>
                    {"badge" in step && step.badge ? (
                      <span className="rounded bg-sky-400/15 px-1.5 py-px font-mono text-[9.5px] text-sky-300">
                        {step.badge}
                      </span>
                    ) : null}
                  </div>
                  <div className="mt-0.5 truncate font-mono text-[11px] text-zinc-500">{step.args}</div>
                  <div className="mt-1 font-mono text-[11px] text-zinc-300">{step.result}</div>
                </div>
              ) : (
                <p
                  className={`rounded-xl px-3 py-2 text-[13px] leading-relaxed ${
                    step.kind === "user" ? "bg-white/[0.06] text-zinc-100" : "bg-sky-500/[0.1] text-zinc-200"
                  }`}
                >
                  {step.text}
                </p>
              )}
            </motion.li>
          ))}
          {shown < steps.length ? (
            <li className="pl-10">
              <span className="inline-flex items-center gap-1.5 text-[11px] text-zinc-500">
                <motion.span
                  className="h-1.5 w-1.5 rounded-full bg-sky-400"
                  animate={{ scale: [1, 1.4, 1], opacity: [1, 0.4, 1] }}
                  transition={{ duration: 1, repeat: Infinity }}
                />
                {copy.calling}
              </span>
            </li>
          ) : null}
        </ol>
      </div>
    </div>
  );
}

function ConfigCard() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].mcp;
  const clients = useMemo(() => getMcpClients(locale), [locale]);
  const [clientId, setClientId] = useState(clients[0].id);
  const [os, setOs] = useState<McpOs>("macos");
  const [copied, setCopied] = useState(false);
  const client = clients.find((c) => c.id === clientId) ?? clients[0];
  const code = useMemo(() => buildMcpConfig(client, os), [client, os]);
  const lang = langFor(client.format);

  async function copyCode() {
    try {
      await navigator.clipboard.writeText(code);
      setCopied(true);
      setTimeout(() => setCopied(false), 1800);
    } catch {
      // clipboard unavailable
    }
  }

  return (
    <div className="flex h-full flex-col overflow-hidden rounded-2xl border border-zinc-900/12 bg-[#0b0f17] text-zinc-100 shadow-card dark:border-white/[0.09]">
      <div className="flex flex-wrap items-center justify-between gap-2 border-b border-white/[0.08] bg-white/[0.02] px-3 py-2.5">
        <div className="no-scrollbar flex gap-1 overflow-x-auto" role="tablist" aria-label={copy.clientsAria}>
          {clients.map((c) => {
            const active = c.id === clientId;
            return (
              <button
                key={c.id}
                type="button"
                role="tab"
                aria-selected={active}
                onClick={() => {
                  setClientId(c.id);
                  setCopied(false);
                }}
                className={`relative shrink-0 rounded-md px-2.5 py-1 text-xs font-medium transition ${
                  active ? "text-sky-300" : "text-zinc-400 hover:bg-white/[0.05] hover:text-zinc-200"
                }`}
              >
                {active ? (
                  <motion.span
                    layoutId="mcp-client"
                    className="absolute inset-0 rounded-md bg-sky-500/15"
                    transition={{ type: "spring", stiffness: 420, damping: 34 }}
                  />
                ) : null}
                <span className="relative">{c.label}</span>
              </button>
            );
          })}
        </div>

        <div className="flex items-center gap-1.5">
          <div className="flex rounded-md border border-white/10 bg-white/[0.03] p-0.5">
            {(Object.keys(OS_LABELS) as McpOs[]).map((key) => (
              <button
                key={key}
                type="button"
                onClick={() => {
                  setOs(key);
                  setCopied(false);
                }}
                aria-pressed={os === key}
                className={`rounded px-2 py-0.5 text-[11px] font-medium transition ${
                  os === key ? "bg-white/15 text-white" : "text-zinc-400 hover:text-zinc-200"
                }`}
              >
                {OS_LABELS[key]}
              </button>
            ))}
          </div>
          <button
            type="button"
            onClick={copyCode}
            className="inline-flex items-center gap-1 rounded-md border border-white/10 bg-white/[0.05] px-2.5 py-1 text-[11px] font-medium text-zinc-200 transition hover:bg-white/10"
          >
            {copied ? <Check className="h-3 w-3 text-emerald-400" /> : <Copy className="h-3 w-3 text-zinc-400" />}
            {copied ? copy.copied : copy.copy}
          </button>
        </div>
      </div>

      <div className="flex-1 px-4 py-3.5">
        <div className="mb-2 truncate font-mono text-[11px] text-zinc-500">{client.path[os]}</div>
        <AnimatePresence mode="wait" initial={false}>
          <motion.pre
            key={`${client.id}-${os}`}
            initial={{ opacity: 0, y: 4 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: -4 }}
            transition={{ duration: 0.18 }}
            className="pt-scroll-dark overflow-x-auto rounded-xl border border-white/[0.06] bg-black/35 px-3.5 py-3 font-mono text-[12px] leading-6 text-zinc-200"
          >
            <code>{highlight(code, lang)}</code>
          </motion.pre>
        </AnimatePresence>
      </div>

      <div className="flex items-center gap-2 border-t border-white/[0.08] bg-white/[0.02] px-4 py-2.5 text-[11.5px] text-zinc-400">
        <Lock className="h-3.5 w-3.5 shrink-0 text-sky-400" />
        <span>
          {copy.footerPrefix} <code className="font-mono text-sky-300">--mcp-stdio</code> {copy.footerSuffix}
        </span>
      </div>
    </div>
  );
}

export function McpSection() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].mcp;
  const tools = getMcpTools(locale);

  return (
    <section
      id="mcp"
      className="relative border-b border-zinc-900/[0.06] bg-[#fafafa] py-20 dark:border-white/[0.06] dark:bg-[#07090e] sm:py-24"
    >
      <div className="mx-auto max-w-6xl px-4 sm:px-6 lg:px-8">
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

        <Stagger stagger={0.08} amount={0.05} className="mt-10 grid items-stretch gap-6 lg:grid-cols-12">
          <motion.div variants={fadeUp} className="min-w-0 lg:col-span-6">
            <Transcript />
          </motion.div>

          <motion.div variants={fadeUp} className="min-w-0 lg:col-span-6">
            <ConfigCard />
          </motion.div>

          {/* Full-width balanced tool capability strip */}
          <motion.div
            variants={fadeUp}
            className="flex flex-col items-start justify-between gap-3 rounded-2xl border border-zinc-900/[0.08] bg-zinc-50/70 px-5 py-4 dark:border-white/[0.08] dark:bg-white/[0.02] lg:col-span-12 xl:flex-row xl:items-center"
          >
            <div className="shrink-0">
              <span className="text-xs font-semibold text-zinc-900 dark:text-zinc-100">
                {copy.toolsTitle(tools.length)}
              </span>
              <span className="ml-2 text-xs text-zinc-500 dark:text-zinc-400">{copy.toolsSubtitle}</span>
            </div>
            <div className="flex flex-wrap gap-1.5">
              {tools.map((tool) => (
                <span
                  key={tool.name}
                  title={tool.desc}
                  className={`inline-flex items-center gap-1.5 rounded-lg border px-2.5 py-1 font-mono text-[11px] ${
                    tool.highlight
                      ? "border-sky-600/25 bg-sky-500/[0.08] text-[#0066d6] dark:border-sky-400/25 dark:text-sky-300"
                      : "border-zinc-900/[0.07] bg-white text-zinc-700 dark:border-white/[0.08] dark:bg-white/[0.04] dark:text-zinc-300"
                  }`}
                >
                  {tool.name}
                </span>
              ))}
            </div>
          </motion.div>
        </Stagger>
      </div>
    </section>
  );
}
