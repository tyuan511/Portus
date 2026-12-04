"use client";

import { useRef, useState, type FormEvent, type KeyboardEvent } from "react";
import { AnimatePresence, motion, useReducedMotion } from "motion/react";
import { Check, Play, ShieldAlert, ShieldCheck, TriangleAlert, X } from "lucide-react";
import { highlight } from "../live/tokenizer";
import { EASE } from "../motion/primitives";

type VerdictKind = "blocked" | "approval" | "allowed";

interface LogEntry {
  id: number;
  kind: VerdictKind | "rejected" | "approved";
  cmd: string;
  title: string;
  detail: string;
}

const PRESETS = [
  { label: "rm -rf 高危", cmd: "rm -rf /var/www/api/logs/*" },
  { label: "重启服务 (审批)", cmd: "systemctl restart portus-api" },
  { label: "只读查日志", cmd: "tail -n 50 /var/www/api/logs/err.log" },
  { label: "容器列表", cmd: "docker ps --format 'table {{.Names}}\\t{{.Status}}'" },
];

function judge(cmd: string): Omit<LogEntry, "id" | "cmd"> | null {
  const s = cmd.trim();
  if (!s) return null;
  if (/\b(rm\s+-[^\s]*r|mkfs|dd\s+if=|shutdown|reboot|poweroff)\b/i.test(s)) {
    return {
      kind: "blocked",
      title: "策略拦截 · 破坏性指令",
      detail: "高危删除或系统关机指令已被主机策略拦截，拒绝经 MCP 自动执行。",
    };
  }
  if (/\b(restart|reload|stop|kill|pkill|chmod|chown|mv|sed\s+-i)\b/i.test(s)) {
    return {
      kind: "approval",
      title: "等待桌面端人工审批",
      detail: "该指令会修改远端服务或文件状态，需在 Portus「实时会话与审批」中批准。",
    };
  }
  return {
    kind: "allowed",
    title: "只读指令 · 策略放行",
    detail: "prod-api-01 已授权只读排查 · 14.2 ms · 已记录会话审计",
  };
}

const KIND_STYLE: Record<LogEntry["kind"], { icon: typeof Check; tone: string; bar: string }> = {
  blocked: { icon: ShieldAlert, tone: "text-rose-700 dark:text-rose-300", bar: "bg-rose-500" },
  approval: { icon: TriangleAlert, tone: "text-amber-700 dark:text-amber-300", bar: "bg-amber-500" },
  allowed: { icon: ShieldCheck, tone: "text-[#0066d6] dark:text-sky-300", bar: "bg-[#007aff]" },
  rejected: { icon: X, tone: "text-zinc-500 dark:text-zinc-400", bar: "bg-zinc-400" },
  approved: { icon: Check, tone: "text-emerald-700 dark:text-emerald-300", bar: "bg-emerald-500" },
};

export function McpGuardDemo() {
  const [input, setInput] = useState(PRESETS[0].cmd);
  const [logs, setLogs] = useState<LogEntry[]>([]);
  const [pending, setPending] = useState<LogEntry | null>(null);
  const [shakeKey, setShakeKey] = useState(0);
  const idRef = useRef(1);
  const reduce = useReducedMotion();

  function push(entry: Omit<LogEntry, "id">, shake = false) {
    const full: LogEntry = { ...entry, id: idRef.current++ };
    setLogs((prev) => [full, ...prev].slice(0, 3));
    if (shake) setShakeKey((k) => k + 1);
  }

  function run(cmd = input) {
    const verdict = judge(cmd);
    if (!verdict) return;
    if (verdict.kind === "approval") {
      setPending({ id: 0, cmd: cmd.trim(), ...verdict });
      return;
    }
    push({ ...verdict, cmd: cmd.trim() }, verdict.kind === "blocked");
  }

  function onSubmit(e: FormEvent) {
    e.preventDefault();
    run();
  }

  function onKey(e: KeyboardEvent<HTMLInputElement>) {
    if ((e.metaKey || e.ctrlKey) && e.key === "Enter") {
      e.preventDefault();
      run();
    }
  }

  return (
    <div className="relative flex h-full flex-col gap-2.5">
      <form
        onSubmit={onSubmit}
        className="flex items-center gap-2 rounded-xl border border-zinc-900/10 bg-zinc-50/60 px-3 py-2 font-mono text-xs focus-within:border-sky-600/40 focus-within:bg-white focus-within:ring-2 focus-within:ring-sky-600/10 dark:border-white/10 dark:bg-[#07090e] dark:focus-within:border-sky-400/40"
      >
        <span className="select-none text-[#007aff] dark:text-sky-400">$</span>
        <input
          value={input}
          onChange={(e) => setInput(e.target.value)}
          onKeyDown={onKey}
          spellCheck={false}
          aria-label="输入模拟 MCP 执行的命令"
          className="min-w-0 flex-1 bg-transparent text-zinc-800 outline-none placeholder:text-zinc-400 dark:text-zinc-100"
        />
        <button
          type="submit"
          className="inline-flex shrink-0 items-center gap-1 rounded-md bg-[#007aff] px-2.5 py-1 font-sans text-[11px] font-medium text-white transition hover:bg-[#005fcc] dark:bg-[#0a84ff] dark:hover:bg-[#2994ff]"
        >
          <Play className="h-3 w-3 fill-current" />
          模拟调用
        </button>
      </form>

      <div className="flex flex-wrap gap-1.5">
        {PRESETS.map((preset) => (
          <button
            key={preset.label}
            type="button"
            onClick={() => {
              setInput(preset.cmd);
              run(preset.cmd);
            }}
            className="rounded-md border border-zinc-900/[0.09] bg-white px-2.5 py-1 text-[11px] font-medium text-zinc-600 transition hover:border-sky-600/30 hover:text-[#0066d6] dark:border-white/[0.09] dark:bg-white/[0.03] dark:text-zinc-300 dark:hover:border-sky-400/35 dark:hover:text-sky-300"
          >
            {preset.label}
          </button>
        ))}
      </div>

      {/* Audit & approval surface */}
      <div className="relative min-h-[246px] flex-1 overflow-hidden rounded-xl border border-zinc-900/[0.08] bg-zinc-50/70 p-3 dark:border-white/[0.08] dark:bg-[#07090e]">
        <AnimatePresence initial={false}>
          {logs.length === 0 ? (
            <motion.p
              key="empty"
              exit={{ opacity: 0 }}
              className="px-2 py-16 text-center text-xs text-zinc-400 dark:text-zinc-500"
            >
              点击上方预设或输入命令，体验 MCP 策略拦截与桌面弹窗审批
            </motion.p>
          ) : null}
        </AnimatePresence>

        <ul className="space-y-2" aria-live="polite">
          <AnimatePresence initial={false}>
            {logs.map((log, i) => {
              const style = KIND_STYLE[log.kind];
              const Icon = style.icon;
              return (
                <motion.li
                  key={log.id}
                  layout
                  initial={{ opacity: 0, y: -8, scale: 0.99 }}
                  animate={{ opacity: 1, y: 0, scale: 1 }}
                  exit={{ opacity: 0 }}
                  transition={{ duration: 0.22, ease: EASE }}
                  className="relative overflow-hidden rounded-lg border border-zinc-900/[0.07] bg-white py-2 pl-3 pr-2.5 dark:border-white/[0.07] dark:bg-[#0e131d]"
                >
                  <span className={`absolute inset-y-0 left-0 w-1 ${style.bar}`} />
                  {i === 0 && log.kind === "blocked" && !reduce ? (
                    <motion.div
                      key={shakeKey}
                      className="flex items-start gap-2"
                      animate={{ x: [0, -4, 4, -3, 3, 0] }}
                      transition={{ duration: 0.4 }}
                    >
                      <Icon className={`mt-0.5 h-3.5 w-3.5 shrink-0 ${style.tone}`} />
                      <div className="min-w-0">
                        <div className={`text-xs font-semibold ${style.tone}`}>{log.title}</div>
                        <div className="mt-0.5 text-[11px] leading-snug text-zinc-500 dark:text-zinc-400">
                          {log.detail}
                        </div>
                      </div>
                    </motion.div>
                  ) : (
                    <div className="flex items-start gap-2">
                      <Icon className={`mt-0.5 h-3.5 w-3.5 shrink-0 ${style.tone}`} />
                      <div className="min-w-0">
                        <div className={`text-xs font-semibold ${style.tone}`}>{log.title}</div>
                        <div className="mt-0.5 text-[11px] leading-snug text-zinc-500 dark:text-zinc-400">
                          {log.detail}
                        </div>
                      </div>
                    </div>
                  )}
                </motion.li>
              );
            })}
          </AnimatePresence>
        </ul>

        {/* Desktop approval modal */}
        <AnimatePresence>
          {pending ? (
            <motion.div
              key="confirm"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              className="absolute inset-0 flex items-center justify-center bg-zinc-950/20 p-4 backdrop-blur-[2px] dark:bg-black/50"
              role="alertdialog"
              aria-modal="true"
              aria-label="MCP 桌面实时审批"
            >
              <motion.div
                initial={{ scale: 0.95, y: 6 }}
                animate={{ scale: 1, y: 0 }}
                exit={{ scale: 0.97 }}
                transition={{ type: "spring", stiffness: 380, damping: 28 }}
                className="w-full max-w-sm rounded-xl border border-amber-500/35 bg-white p-4 shadow-xl dark:border-amber-400/35 dark:bg-[#0e131d]"
              >
                <div className="flex items-start gap-2.5">
                  <TriangleAlert className="mt-0.5 h-4 w-4 shrink-0 text-amber-500" />
                  <div className="min-w-0 flex-1">
                    <div className="text-xs font-semibold text-zinc-950 dark:text-white">
                      {pending.title} · prod-api-01
                    </div>
                    <p className="mt-1 text-[11.5px] leading-relaxed text-zinc-500 dark:text-zinc-400">
                      {pending.detail}
                    </p>
                    <pre className="mt-2 overflow-x-auto rounded-md bg-zinc-100 px-2.5 py-1.5 font-mono text-[11px] text-zinc-800 dark:bg-black/40 dark:text-zinc-200">
                      {highlight(pending.cmd, "shell")}
                    </pre>
                  </div>
                </div>
                <div className="mt-3 flex justify-end gap-2">
                  <button
                    type="button"
                    onClick={() => {
                      push({
                        kind: "rejected",
                        cmd: pending.cmd,
                        title: "已拒绝审批请求",
                        detail: "MCP 客户端已收到拒绝回执，远端未执行任何指令。",
                      });
                      setPending(null);
                    }}
                    className="rounded-lg border border-zinc-900/10 bg-white px-2.5 py-1 text-xs font-medium text-zinc-700 transition hover:bg-zinc-50 dark:border-white/12 dark:bg-white/[0.05] dark:text-zinc-200"
                  >
                    拒绝
                  </button>
                  <button
                    type="button"
                    autoFocus
                    onClick={() => {
                      push({
                        kind: "approved",
                        cmd: pending.cmd,
                        title: "已批准并执行完成",
                        detail: "退出码 0 · 耗时 86 ms · 全程输出已归档至审计回放。",
                      });
                      setPending(null);
                    }}
                    className="rounded-lg bg-[#007aff] px-2.5 py-1 text-xs font-medium text-white transition hover:bg-[#005fcc]"
                  >
                    批准执行
                  </button>
                </div>
              </motion.div>
            </motion.div>
          ) : null}
        </AnimatePresence>
      </div>
    </div>
  );
}
