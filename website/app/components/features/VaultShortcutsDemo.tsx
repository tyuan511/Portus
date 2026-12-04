"use client";

import { useRef, useState } from "react";
import { AnimatePresence, motion, useInView } from "motion/react";
import { Check, Copy, Keyboard, Lock, ShieldCheck } from "lucide-react";
import { SHORTCUTS } from "../../data/portus";
import { highlight } from "../live/tokenizer";
import { EASE, Kbd, useCountUp } from "../motion/primitives";

const VAULT_SCOPES = [
  { id: "hosts", label: "SSH / Mosh / 串口主机", count: 6, note: "含跳板与分组" },
  { id: "keys", label: "密钥库与密码凭据", count: 4, note: "Ed25519 / RSA" },
  { id: "tunnels", label: "端口转发规则", count: 3, note: "L / R / SOCKS5" },
  { id: "snippets", label: "常用命令片段", count: 5, note: "一键注入终端" },
];

const VAULT_MANIFEST = `{
  "format": "portus-vault/v1",
  "kdf": "Argon2id (19 MiB mmap, immediate munmap)",
  "cipher": "AES-256-GCM",
  "compat": [".portus-vault", ".bulwark-vault"],
  "scopes": ["hosts(6)", "keys(4)", "tunnels(3)", "snippets(5)"]
}`;

function Counter({ value, start }: { value: number; start: boolean }) {
  const n = useCountUp(value, start, { duration: 1.0 });
  return <>{n}</>;
}

export function VaultShortcutsDemo() {
  const [mode, setMode] = useState<"vault" | "shortcuts">("vault");
  const [showManifest, setShowManifest] = useState(false);
  const [copied, setCopied] = useState(false);
  const [checked, setChecked] = useState<Record<string, boolean>>({
    hosts: true,
    keys: true,
    tunnels: true,
    snippets: true,
  });
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, { once: true, amount: 0.3 });

  async function copyManifest() {
    try {
      await navigator.clipboard.writeText(VAULT_MANIFEST);
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    } catch {
      // clipboard unavailable
    }
  }

  return (
    <div ref={ref} className="flex h-full flex-col gap-2.5">
      <div className="flex flex-wrap items-center justify-between gap-2">
        <div className="relative flex rounded-lg border border-zinc-900/10 bg-zinc-50 p-0.5 dark:border-white/10 dark:bg-white/[0.04]">
          {(
            [
              { id: "vault", label: "加密金库" },
              { id: "shortcuts", label: "快捷键" },
            ] as const
          ).map((m) => (
            <button
              key={m.id}
              type="button"
              onClick={() => {
                setMode(m.id);
                setShowManifest(false);
              }}
              aria-pressed={mode === m.id}
              className={`relative rounded-md px-2.5 py-1 text-[11px] font-medium transition-colors ${
                mode === m.id
                  ? "text-white"
                  : "text-zinc-500 hover:text-zinc-900 dark:text-zinc-400 dark:hover:text-white"
              }`}
            >
              {mode === m.id ? (
                <motion.span
                  layoutId="vault-mode"
                  className="absolute inset-0 rounded-md bg-[#007aff] dark:bg-[#0a84ff]"
                  transition={{ type: "spring", stiffness: 420, damping: 34 }}
                />
              ) : null}
              <span className="relative">{m.label}</span>
            </button>
          ))}
        </div>

        {mode === "vault" ? (
          <button
            type="button"
            onClick={() => setShowManifest((v) => !v)}
            className="inline-flex items-center gap-1 rounded-md border border-zinc-900/12 bg-zinc-950 px-2.5 py-1 text-[11px] font-medium text-white transition hover:bg-zinc-800 dark:border-white/15 dark:bg-white dark:text-zinc-950 dark:hover:bg-zinc-200"
          >
            <Lock className="h-3 w-3" />
            {showManifest ? "返回选择" : "查看加密结构"}
          </button>
        ) : (
          <button
            type="button"
            onClick={() => window.dispatchEvent(new CustomEvent("portus:open-palette"))}
            className="inline-flex items-center gap-1 rounded-md border border-zinc-900/12 bg-white px-2.5 py-1 text-[11px] font-medium text-zinc-700 transition hover:bg-zinc-50 dark:border-white/12 dark:bg-white/[0.05] dark:text-zinc-200"
          >
            <Keyboard className="h-3 w-3" />
            试按 ⌘K
          </button>
        )}
      </div>

      <div className="flex-1 overflow-hidden rounded-xl border border-zinc-900/[0.08] bg-white dark:border-white/[0.08] dark:bg-[#07090e]">
        <AnimatePresence mode="wait" initial={false}>
          {mode === "vault" && showManifest ? (
            <motion.div
              key="manifest"
              initial={{ opacity: 0, y: 6 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0, y: -6 }}
              transition={{ duration: 0.2, ease: EASE }}
              className="flex flex-col"
            >
              <div className="flex items-center justify-between border-b border-zinc-900/[0.07] bg-zinc-50/80 px-3 py-2 dark:border-white/[0.07] dark:bg-white/[0.025]">
                <span className="inline-flex items-center gap-1.5 text-[11px] font-medium text-zinc-600 dark:text-zinc-300">
                  <ShieldCheck className="h-3 w-3 text-[#007aff] dark:text-sky-400" />
                  backup.portus-vault · Argon2id + AES-256-GCM
                </span>
                <button
                  type="button"
                  onClick={copyManifest}
                  className="inline-flex items-center gap-1 rounded border border-zinc-900/10 px-2 py-0.5 text-[11px] text-zinc-600 transition hover:bg-zinc-100 dark:border-white/12 dark:text-zinc-300 dark:hover:bg-white/10"
                >
                  {copied ? <Check className="h-3 w-3 text-emerald-500" /> : <Copy className="h-3 w-3" />}
                  {copied ? "已复制" : "复制"}
                </button>
              </div>
              <pre className="overflow-x-auto px-3 py-2.5 font-mono text-[11px] leading-[22px]">
                {VAULT_MANIFEST.split("\n").map((line, i) => (
                  <div key={i}>{highlight(line, "json")}</div>
                ))}
              </pre>
            </motion.div>
          ) : mode === "vault" ? (
            <motion.div
              key="vault"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.18 }}
              className="p-3"
            >
              <div className="grid grid-cols-3 gap-2">
                <div className="rounded-lg border border-zinc-900/[0.07] bg-zinc-50/80 px-2.5 py-2 dark:border-white/[0.07] dark:bg-white/[0.03]">
                  <div className="font-mono text-base font-semibold tabular-nums text-[#0066d6] dark:text-sky-300">
                    256<span className="ml-0.5 text-[10px]">bit</span>
                  </div>
                  <div className="text-[10px] text-zinc-500 dark:text-zinc-400">AES-GCM 加密</div>
                </div>
                <div className="rounded-lg border border-zinc-900/[0.07] bg-zinc-50/80 px-2.5 py-2 dark:border-white/[0.07] dark:bg-white/[0.03]">
                  <div className="font-mono text-base font-semibold tabular-nums text-emerald-700 dark:text-emerald-300">
                    <Counter value={18} start={inView} />
                  </div>
                  <div className="text-[10px] text-zinc-500 dark:text-zinc-400">项配置已就绪</div>
                </div>
                <div className="rounded-lg border border-zinc-900/[0.07] bg-zinc-50/80 px-2.5 py-2 dark:border-white/[0.07] dark:bg-white/[0.03]">
                  <div className="font-mono text-base font-semibold tabular-nums text-amber-700 dark:text-amber-300">
                    0<span className="ml-0.5 text-[10px]">MB</span>
                  </div>
                  <div className="text-[10px] text-zinc-500 dark:text-zinc-400">派生内存滞留</div>
                </div>
              </div>

              <ul className="mt-2.5 divide-y divide-zinc-900/[0.05] dark:divide-white/[0.05]">
                {VAULT_SCOPES.map((item) => (
                  <li
                    key={item.id}
                    className="flex items-center justify-between px-1.5 py-2 text-[12px]"
                  >
                    <label className="inline-flex cursor-pointer items-center gap-2 text-zinc-800 dark:text-zinc-200">
                      <input
                        type="checkbox"
                        checked={Boolean(checked[item.id])}
                        onChange={() =>
                          setChecked((prev) => ({ ...prev, [item.id]: !prev[item.id] }))
                        }
                        className="accent-[#007aff]"
                      />
                      <span>{item.label}</span>
                    </label>
                    <span className="font-mono text-[10.5px] text-zinc-400 dark:text-zinc-500">
                      {item.note} · {item.count}
                    </span>
                  </li>
                ))}
              </ul>
            </motion.div>
          ) : (
            <motion.div
              key="shortcuts"
              initial={{ opacity: 0 }}
              animate={{ opacity: 1 }}
              exit={{ opacity: 0 }}
              transition={{ duration: 0.18 }}
              className="divide-y divide-zinc-900/[0.06] px-3 py-1 dark:divide-white/[0.06]"
            >
              {SHORTCUTS.map((s) => (
                <div key={s.keys} className="flex items-center justify-between gap-3 py-2.5">
                  <span className="text-xs text-zinc-700 dark:text-zinc-300">{s.label}</span>
                  <Kbd className="px-1.5 font-mono">{s.keys}</Kbd>
                </div>
              ))}
            </motion.div>
          )}
        </AnimatePresence>
      </div>
    </div>
  );
}
