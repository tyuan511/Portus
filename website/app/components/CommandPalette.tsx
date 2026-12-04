"use client";

import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import {
  ArrowDown,
  ArrowUp,
  CornerDownLeft,
  Download,
  FolderSync,
  Gauge,
  Image as ImageIcon,
  KeyRound,
  LayoutGrid,
  Moon,
  Network,
  Package,
  Search,
  Server,
  ShieldAlert,
  Sun,
  Terminal,
  Zap,
  type LucideIcon,
} from "lucide-react";
import {
  PROTOCOLS,
  RELEASES_URL,
  REPO_URL,
  type LatestReleaseData,
} from "../data/portus";
import { EASE, Kbd } from "./motion/primitives";

export const OPEN_PALETTE_EVENT = "portus:open-palette";
export const SELECT_PROTOCOL_EVENT = "portus:select-protocol";

interface Command {
  id: string;
  group: string;
  label: string;
  hint?: string;
  keywords?: string;
  icon: LucideIcon;
  run: () => void;
}

function scrollToHash(hash: string) {
  const el = document.querySelector(hash);
  if (el) {
    el.scrollIntoView({ behavior: "smooth", block: "start" });
    window.history.replaceState(null, "", hash);
  }
}

function openUrl(url: string) {
  window.open(url, "_blank", "noopener,noreferrer");
}

function toggleTheme() {
  const next = !document.documentElement.classList.contains("dark");
  document.documentElement.classList.toggle("dark", next);
  try {
    localStorage.setItem("portus-theme", next ? "dark" : "light");
  } catch {
    // localStorage unavailable
  }
  window.dispatchEvent(new Event("portus-theme-change"));
}

function score(label: string, keywords: string, query: string): number {
  if (!query) return 1;
  const l = label.toLowerCase();
  const k = keywords.toLowerCase();
  if (l.startsWith(query)) return 6;
  if (l.includes(query)) return 5;
  if (k.includes(query)) return 4;
  let i = 0;
  for (const ch of l) {
    if (ch === query[i]) i += 1;
    if (i === query.length) return 2;
  }
  return 0;
}

export function CommandPalette({ release }: { release: LatestReleaseData }) {
  const [open, setOpen] = useState(false);
  const [query, setQuery] = useState("");
  const [index, setIndex] = useState(0);
  const inputRef = useRef<HTMLInputElement>(null);
  const listRef = useRef<HTMLDivElement>(null);
  const lastFocus = useRef<HTMLElement | null>(null);

  const close = useCallback(() => setOpen(false), []);
  const openRef = useRef(false);
  useEffect(() => {
    openRef.current = open;
  }, [open]);

  const openPalette = useCallback(() => {
    setQuery("");
    setIndex(0);
    setOpen(true);
  }, []);

  useEffect(() => {
    function onKey(e: KeyboardEvent) {
      if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === "k") {
        e.preventDefault();
        if (openRef.current) setOpen(false);
        else openPalette();
        return;
      }
      if (e.key === "Escape") {
        setOpen(false);
      }
    }
    function onOpen() {
      openPalette();
    }
    window.addEventListener("keydown", onKey);
    window.addEventListener(OPEN_PALETTE_EVENT, onOpen);
    return () => {
      window.removeEventListener("keydown", onKey);
      window.removeEventListener(OPEN_PALETTE_EVENT, onOpen);
    };
  }, [openPalette]);

  useEffect(() => {
    if (!open) return;
    lastFocus.current = document.activeElement as HTMLElement | null;
    const previous = document.body.style.overflow;
    document.body.style.overflow = "hidden";
    const id = requestAnimationFrame(() => inputRef.current?.focus());
    return () => {
      document.body.style.overflow = previous;
      cancelAnimationFrame(id);
      lastFocus.current?.focus?.();
    };
  }, [open]);

  const commands = useMemo<Command[]>(() => {
    const jump = (id: string, label: string, icon: LucideIcon, keywords = ""): Command => ({
      id: `jump-${id}`,
      group: "跳转",
      label,
      icon,
      keywords,
      run: () => scrollToHash(`#${id}`),
    });
    const feature = (anchor: string, label: string, icon: LucideIcon, keywords: string): Command => ({
      id: `feat-${anchor}`,
      group: "核心功能",
      label,
      icon,
      keywords,
      run: () => scrollToHash(`#${anchor}`),
    });
    return [
      jump("top", "回到顶部", LayoutGrid, "home 首页"),
      jump("showcase", "产品实景截图", ImageIcon, "截图 screenshots tour"),
      jump("protocols", "多协议与工作区引擎", Server, "ssh mosh telnet serial sftp docker"),
      jump("features", "核心能力演示", LayoutGrid, "功能 features demo"),
      jump("performance", "体积与性能实测", Gauge, "内存 体积 大小 快 benchmark pty"),
      jump("mcp", "接入本地 stdio MCP", Terminal, "ai agent claude cursor codex"),
      jump("download", "下载安装包", Download, "download 安装 mac windows linux"),
      feature("feat-mcp-guard", "MCP 策略审批与命令拦截", ShieldAlert, "mcp 拦截 审批 rm 审计"),
      feature("feat-topology", "多级跳板机与端口转发拓扑", Network, "jump host proxyjump socks5 隧道"),
      feature("feat-sftp", "SFTP 文件抽屉与路径注入", FolderSync, "sftp 上传 下载 路径 抽屉"),
      feature("feat-vault", "AES-256-GCM 加密金库与快捷键", KeyRound, "vault argon2 加密 快捷键"),
      ...PROTOCOLS.map<Command>((engine) => ({
        id: `proto-${engine.id}`,
        group: "协议与模块",
        label: engine.name,
        hint: engine.badge,
        icon: Server,
        keywords: `${engine.category} ${engine.protocols.join(" ")}`,
        run: () => {
          window.dispatchEvent(new CustomEvent(SELECT_PROTOCOL_EVENT, { detail: { id: engine.id } }));
          scrollToHash("#protocols");
        },
      })),
      ...release.assets.map<Command>((pkg) => ({
        id: `pkg-${pkg.id}`,
        group: "下载",
        label: `${pkg.osLabel} · ${pkg.archLabel}`,
        hint: pkg.sizeLabel,
        icon: Download,
        keywords: `download ${pkg.id} ${pkg.badge}`,
        run: () => openUrl(pkg.url),
      })),
      {
        id: "theme",
        group: "外观",
        label: "切换深色 / 浅色模式",
        icon: typeof document !== "undefined" && document.documentElement.classList.contains("dark") ? Sun : Moon,
        keywords: "theme dark light 深色 浅色 主题",
        run: toggleTheme,
      },
      {
        id: "gh",
        group: "链接",
        label: "GitHub 仓库",
        hint: "↗",
        icon: Package,
        keywords: "github source 源码",
        run: () => openUrl(REPO_URL),
      },
      {
        id: "releases",
        group: "链接",
        label: "全部发布版本",
        hint: "↗",
        icon: Zap,
        keywords: "releases changelog 版本",
        run: () => openUrl(RELEASES_URL),
      },
    ];
  }, [release]);

  const results = useMemo(() => {
    const q = query.trim().toLowerCase();
    return commands
      .map((cmd, order) => ({ cmd, order, s: score(cmd.label, cmd.keywords ?? "", q) }))
      .filter((item) => item.s > 0)
      .sort((a, b) => b.s - a.s || a.order - b.order)
      .map((item) => item.cmd);
  }, [commands, query]);

  useEffect(() => {
    if (!open) return;
    const node = listRef.current?.querySelector<HTMLElement>(`[data-index="${index}"]`);
    node?.scrollIntoView({ block: "nearest" });
  }, [index, open, results.length]);

  const run = useCallback(
    (cmd: Command | undefined) => {
      if (!cmd) return;
      close();
      requestAnimationFrame(() => cmd.run());
    },
    [close],
  );

  return (
    <AnimatePresence>
      {open ? (
        <motion.div
          key="palette"
          className="fixed inset-0 z-[100] flex items-start justify-center px-4 pt-[12vh]"
          initial={{ opacity: 0 }}
          animate={{ opacity: 1 }}
          exit={{ opacity: 0 }}
          transition={{ duration: 0.18 }}
          role="dialog"
          aria-modal="true"
          aria-label="命令面板"
        >
          <motion.div
            className="absolute inset-0 bg-slate-950/45 backdrop-blur-sm dark:bg-black/60"
            onClick={close}
            initial={{ opacity: 0 }}
            animate={{ opacity: 1 }}
            exit={{ opacity: 0 }}
          />
          <motion.div
            className="relative w-full max-w-xl overflow-hidden rounded-2xl border border-zinc-900/12 bg-white shadow-2xl shadow-zinc-950/20 dark:border-white/12 dark:bg-[#0e131d]"
            initial={{ opacity: 0, scale: 0.96, y: -10 }}
            animate={{ opacity: 1, scale: 1, y: 0 }}
            exit={{ opacity: 0, scale: 0.97, y: -6 }}
            transition={{ duration: 0.22, ease: EASE }}
          >
            <div className="flex items-center gap-3 border-b border-slate-900/[0.07] px-4 py-3 dark:border-white/[0.08]">
              <Search className="h-4 w-4 shrink-0 text-slate-400" />
              <input
                ref={inputRef}
                value={query}
                onChange={(e) => {
                  setQuery(e.target.value);
                  setIndex(0);
                }}
                onKeyDown={(e) => {
                  if (e.key === "ArrowDown") {
                    e.preventDefault();
                    setIndex((i) => Math.min(results.length - 1, i + 1));
                  } else if (e.key === "ArrowUp") {
                    e.preventDefault();
                    setIndex((i) => Math.max(0, i - 1));
                  } else if (e.key === "Enter") {
                    e.preventDefault();
                    run(results[index]);
                  }
                }}
                placeholder="搜索协议、核心功能、下载平台…"
                className="h-8 flex-1 bg-transparent text-sm text-slate-900 outline-none placeholder:text-slate-400 dark:text-white"
                aria-label="搜索命令"
                aria-controls="palette-results"
                aria-activedescendant={results[index] ? `cmd-${results[index].id}` : undefined}
              />
              <Kbd>esc</Kbd>
            </div>

            <div ref={listRef} id="palette-results" className="max-h-[52vh] overflow-y-auto p-2" role="listbox">
              {results.length === 0 ? (
                <div className="px-3 py-10 text-center text-sm text-slate-500 dark:text-slate-400">
                  没有匹配「{query}」的命令
                </div>
              ) : null}
              {results.map((cmd, i) => {
                const Icon = cmd.icon;
                const showHeader = i === 0 || results[i - 1].group !== cmd.group;
                const active = i === index;
                return (
                  <div key={cmd.id}>
                    {showHeader ? (
                      <div className="px-3 pb-1 pt-2.5 font-mono text-[10px] font-semibold uppercase tracking-wider text-slate-400 dark:text-slate-500">
                        {cmd.group}
                      </div>
                    ) : null}
                    <button
                      type="button"
                      id={`cmd-${cmd.id}`}
                      data-index={i}
                      role="option"
                      aria-selected={active}
                      onMouseEnter={() => setIndex(i)}
                      onClick={() => run(cmd)}
                      className={`flex w-full items-center gap-3 rounded-lg px-3 py-2 text-left text-sm transition-colors ${
                        active
                          ? "bg-slate-900/[0.05] text-slate-950 dark:bg-white/[0.08] dark:text-white"
                          : "text-slate-700 dark:text-slate-200"
                      }`}
                    >
                      <span
                        className={`flex h-7 w-7 shrink-0 items-center justify-center rounded-md ${
                          active
                            ? "bg-sky-600/10 text-[#0066d6] dark:bg-sky-400/15 dark:text-sky-300"
                            : "bg-slate-100 text-slate-500 dark:bg-white/[0.06] dark:text-slate-400"
                        }`}
                      >
                        <Icon className="h-3.5 w-3.5" />
                      </span>
                      <span className="min-w-0 flex-1 truncate">{cmd.label}</span>
                      {cmd.hint ? (
                        <span className="shrink-0 font-mono text-[11px] text-slate-400 dark:text-slate-500">
                          {cmd.hint}
                        </span>
                      ) : null}
                      {active ? <CornerDownLeft className="h-3.5 w-3.5 shrink-0 text-slate-400" /> : null}
                    </button>
                  </div>
                );
              })}
            </div>

            <div className="flex items-center gap-4 border-t border-slate-900/[0.07] px-4 py-2 text-[11px] text-slate-500 dark:border-white/[0.08] dark:text-slate-400">
              <span className="inline-flex items-center gap-1">
                <Kbd>
                  <ArrowUp className="h-2.5 w-2.5" />
                </Kbd>
                <Kbd>
                  <ArrowDown className="h-2.5 w-2.5" />
                </Kbd>{" "}
                选择
              </span>
              <span className="inline-flex items-center gap-1">
                <Kbd>↵</Kbd> 打开
              </span>
              <span className="ml-auto hidden sm:inline">和 Portus 里的 ⌘K 快速连接面板一样顺手</span>
            </div>
          </motion.div>
        </motion.div>
      ) : null}
    </AnimatePresence>
  );
}
