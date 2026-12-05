"use client";

import { useRef, useState } from "react";
import { AnimatePresence, motion } from "motion/react";
import { ArrowUp, FileCode2, Folder, Lock, Terminal, Upload } from "lucide-react";
import { SITE_COPY } from "../../data/i18n";
import { useLocale } from "../LocaleContext";
import { EASE } from "../motion/primitives";

interface RemoteEntry {
  name: string;
  kind: "dir" | "file" | "secret" | "binary";
  size: string;
  perm: string;
}

const TREE: Record<string, RemoteEntry[]> = {
  "/var/www/api": [
    { name: "config/", kind: "dir", size: "—", perm: "drwxr-xr-x" },
    { name: "logs/", kind: "dir", size: "—", perm: "drwxr-xr-x" },
    { name: ".env.production", kind: "secret", size: "1.1 KB", perm: "-rw-------" },
    { name: "nginx.conf", kind: "file", size: "3.8 KB", perm: "-rw-r--r--" },
    { name: "portus-api", kind: "binary", size: "18.6 MB", perm: "-rwxr-xr-x" },
  ],
  "/var/www/api/config": [
    { name: "routes.toml", kind: "file", size: "2.4 KB", perm: "-rw-r--r--" },
    { name: "tls-cert.pem", kind: "secret", size: "4.2 KB", perm: "-rw-------" },
    { name: "upstream.conf", kind: "file", size: "1.6 KB", perm: "-rw-r--r--" },
  ],
  "/var/www/api/logs": [
    { name: "access.log", kind: "file", size: "42.8 MB", perm: "-rw-r--r--" },
    { name: "err.log", kind: "file", size: "612 KB", perm: "-rw-r--r--" },
    { name: "audit-mcp.jsonl", kind: "file", size: "184 KB", perm: "-rw-r-----" },
  ],
};

export function SftpDrawerDemo() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].sftpDrawer;
  const [cwd, setCwd] = useState("/var/www/api");
  const [uploaded, setUploaded] = useState(false);
  const [uploading, setUploading] = useState(false);
  const [injected, setInjected] = useState<string | null>(null);
  const timerRef = useRef<number | null>(null);

  const baseEntries = TREE[cwd] ?? TREE["/var/www/api"];
  const entries: RemoteEntry[] =
    cwd === "/var/www/api" && uploaded
      ? [
          ...baseEntries,
          { name: "release-v0.3.1.tar.gz", kind: "binary", size: "4.7 MB", perm: "-rw-r--r--" },
        ]
      : baseEntries;

  function triggerInject(entry: RemoteEntry) {
    if (entry.kind === "dir") {
      const next = `${cwd}/${entry.name.replace(/\/$/, "")}`;
      if (TREE[next]) setCwd(next);
      return;
    }
    const fullPath = `${cwd}/${entry.name}`;
    setInjected(fullPath);
    if (timerRef.current) clearTimeout(timerRef.current);
    timerRef.current = window.setTimeout(() => setInjected(null), 3200);
  }

  function simulateUpload() {
    if (uploading) return;
    setCwd("/var/www/api");
    setUploading(true);
    window.setTimeout(() => {
      setUploading(false);
      setUploaded(true);
    }, 950);
  }

  return (
    <div className="relative flex h-full flex-col gap-2.5">
      <div className="flex items-center justify-between gap-2">
        <div className="flex min-w-0 items-center gap-1.5">
          {cwd !== "/var/www/api" ? (
            <button
              type="button"
              onClick={() => setCwd("/var/www/api")}
              aria-label={copy.upAria}
              className="flex h-6 w-6 shrink-0 items-center justify-center rounded-md border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300"
            >
              <ArrowUp className="h-3 w-3" />
            </button>
          ) : null}
          <span className="truncate font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
            SFTP · {cwd}
          </span>
        </div>

        <button
          type="button"
          onClick={simulateUpload}
          disabled={uploading}
          className="inline-flex shrink-0 items-center gap-1.5 rounded-md bg-[#007aff] px-2.5 py-1 text-[11px] font-medium text-white transition hover:bg-[#005fcc] disabled:opacity-60 dark:bg-[#0a84ff] dark:hover:bg-[#2994ff]"
        >
          <Upload className="h-3 w-3" />
          {uploading ? copy.uploading : uploaded ? copy.reupload : copy.upload}
        </button>
      </div>

      {/* Upload progress stripe */}
      <AnimatePresence>
        {uploading ? (
          <motion.div
            initial={{ opacity: 0, height: 0 }}
            animate={{ opacity: 1, height: "auto" }}
            exit={{ opacity: 0, height: 0 }}
            className="overflow-hidden"
          >
            <div className="rounded-lg border border-sky-600/25 bg-sky-500/[0.06] px-3 py-2 text-[11px]">
              <div className="flex items-center justify-between font-mono text-[#0066d6] dark:text-sky-300">
                <span>release-v0.3.1.tar.gz</span>
                <span>{copy.streamsLabel}</span>
              </div>
              <div className="mt-1.5 h-1.5 w-full overflow-hidden rounded-full bg-sky-500/15">
                <motion.div
                  className="pt-stripes h-full rounded-full bg-[#007aff] dark:bg-sky-400"
                  initial={{ width: "8%" }}
                  animate={{ width: "100%" }}
                  transition={{ duration: 0.9, ease: "easeOut" }}
                />
              </div>
            </div>
          </motion.div>
        ) : null}
      </AnimatePresence>

      {/* Remote directory table */}
      <div className="flex-1 overflow-x-auto rounded-xl border border-zinc-900/[0.08] bg-white dark:border-white/[0.08] dark:bg-[#07090e]">
        <table className="w-full border-collapse font-mono text-[11.5px]">
          <thead>
            <tr className="bg-zinc-50/90 text-left dark:bg-white/[0.03]">
              <th className="border-b border-zinc-900/[0.06] px-3 py-2 font-medium text-zinc-700 dark:border-white/[0.06] dark:text-zinc-200">
                {copy.colName}
              </th>
              <th className="hidden border-b border-zinc-900/[0.06] px-2.5 py-2 font-medium text-zinc-500 sm:table-cell dark:border-white/[0.06] dark:text-zinc-400">
                {copy.colPerm}
              </th>
              <th className="border-b border-zinc-900/[0.06] px-3 py-2 text-right font-medium text-zinc-500 dark:border-white/[0.06] dark:text-zinc-400">
                {copy.colSize}
              </th>
            </tr>
          </thead>
          <tbody>
            {entries.map((entry, idx) => (
              <tr
                key={`${cwd}-${entry.name}`}
                onClick={() => triggerInject(entry)}
                className={`cursor-pointer transition-colors hover:bg-sky-500/[0.07] dark:hover:bg-sky-400/[0.08] ${
                  idx % 2 === 1 ? "bg-zinc-50/50 dark:bg-white/[0.015]" : ""
                }`}
              >
                <td className="border-b border-zinc-900/[0.05] px-3 py-2 text-zinc-800 dark:border-white/[0.05] dark:text-zinc-200">
                  <span className="inline-flex items-center gap-2">
                    {entry.kind === "dir" ? (
                      <Folder className="h-3.5 w-3.5 shrink-0 text-sky-500" />
                    ) : entry.kind === "secret" ? (
                      <Lock className="h-3.5 w-3.5 shrink-0 text-amber-500" />
                    ) : entry.kind === "binary" ? (
                      <Terminal className="h-3.5 w-3.5 shrink-0 text-emerald-500" />
                    ) : (
                      <FileCode2 className="h-3.5 w-3.5 shrink-0 text-zinc-400" />
                    )}
                    <span className={entry.kind === "dir" ? "font-medium text-sky-700 dark:text-sky-300" : ""}>
                      {entry.name}
                    </span>
                  </span>
                </td>
                <td className="hidden border-b border-zinc-900/[0.05] px-2.5 py-2 text-zinc-400 sm:table-cell dark:border-white/[0.05] dark:text-zinc-500">
                  {entry.perm}
                </td>
                <td className="border-b border-zinc-900/[0.05] px-3 py-2 text-right tabular-nums text-zinc-500 dark:border-white/[0.05] dark:text-zinc-400">
                  {entry.size}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>

      <div className="flex items-center justify-between text-[11px] text-zinc-400 dark:text-zinc-500">
        <span>{copy.hintLeft}</span>
        <span className="hidden font-mono sm:inline">{copy.hintRight}</span>
      </div>

      {/* Path injection toast */}
      <AnimatePresence>
        {injected ? (
          <motion.div
            key={injected}
            initial={{ opacity: 0, y: 10 }}
            animate={{ opacity: 1, y: 0 }}
            exit={{ opacity: 0, y: 10 }}
            transition={{ duration: 0.2, ease: EASE }}
            className="absolute inset-x-3 bottom-3 overflow-hidden rounded-lg border border-sky-600/30 bg-white px-3 py-2 shadow-lg dark:border-sky-400/35 dark:bg-[#0e131d]"
            role="status"
          >
            <div className="flex items-center justify-between text-[11px]">
              <span className="font-semibold text-[#0066d6] dark:text-sky-300">{copy.injectedTitle}</span>
              <button
                type="button"
                onClick={() => setInjected(null)}
                className="text-zinc-400 hover:text-zinc-700 dark:hover:text-white"
              >
                {copy.close}
              </button>
            </div>
            <div className="mt-1 truncate font-mono text-[11px] text-zinc-700 dark:text-zinc-200">
              $ tail -f {injected}
            </div>
          </motion.div>
        ) : null}
      </AnimatePresence>
    </div>
  );
}
