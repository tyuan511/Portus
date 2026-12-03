import Image from "next/image";
import { RELEASES_URL, REPO_URL } from "../data/portus";

export function Footer({ tag }: { tag: string }) {
  return (
    <footer className="border-t border-slate-900/10 bg-[#eef2f8] py-10 dark:border-white/10 dark:bg-[#080a0e]">
      <div className="mx-auto flex max-w-6xl flex-col items-start justify-between gap-6 px-4 sm:flex-row sm:items-center sm:px-6">
        <div className="flex items-center gap-2.5">
          <Image
            src="/images/logo.png"
            alt="Portus"
            width={22}
            height={22}
            className="rounded-md"
          />
          <span className="text-sm text-slate-600 dark:text-white/70">
            Portus {tag} · Rust &amp; GPUI 原生终端与 SSH 工作台
          </span>
        </div>

        <div className="flex flex-wrap items-center gap-6 text-xs text-slate-500 dark:text-white/50">
          <a
            href={REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-slate-900 dark:hover:text-white"
          >
            GitHub 仓库
          </a>
          <a
            href={RELEASES_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-slate-900 dark:hover:text-white"
          >
            Releases 下载
          </a>
          <a
            href={`${REPO_URL}/blob/main/benchmarks/pty-grid.md`}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-slate-900 dark:hover:text-white"
          >
            PTY 性能基准
          </a>
          <a
            href={`${REPO_URL}/issues`}
            target="_blank"
            rel="noopener noreferrer"
            className="transition hover:text-slate-900 dark:hover:text-white"
          >
            问题反馈
          </a>
        </div>
      </div>
    </footer>
  );
}
