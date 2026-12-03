import { BENCHMARKS, REPO_URL, SHORTCUTS } from "../data/portus";

export function BenchmarkSection() {
  return (
    <section id="benchmark" className="scroll-mt-20 py-20 sm:py-24">
      <div className="mx-auto max-w-6xl px-4 sm:px-6">
        <div className="grid grid-cols-1 gap-6 lg:grid-cols-12">
          {/* PTY Benchmark Card */}
          <div className="rounded-2xl border border-slate-900/10 bg-white p-6 shadow-xs dark:border-white/10 dark:bg-[#10131c]/90 dark:shadow-none sm:p-8 lg:col-span-7">
            <span className="inline-block font-mono text-xs font-semibold uppercase tracking-widest text-sky-600 dark:text-sky-400">
              PTY Grid Benchmark
            </span>
            <h2 className="mt-2 text-2xl font-bold tracking-tight text-slate-900 dark:text-white">
              16 MiB 密集终端输出 A/B 实测
            </h2>
            <p className="mt-2 text-xs leading-relaxed text-slate-500 dark:text-white/55">
              Apple M2 · 120×40 网格 · 8,388,608 行输出（24 MiB PTY 流）· 对比上游 alacritty_terminal 0.26.0 与 Portus 本地补丁版中位数耗时
            </p>

            <div className="mt-7 space-y-6">
              {BENCHMARKS.map((item) => (
                <div key={item.title} className="space-y-2.5">
                  <div className="flex flex-wrap items-center justify-between gap-2 text-sm">
                    <span className="font-medium text-slate-900 dark:text-white/90">
                      {item.title}
                    </span>
                    <span className="rounded-md border border-emerald-500/25 bg-emerald-500/10 px-2 py-0.5 font-mono text-xs font-medium text-emerald-700 dark:border-emerald-400/25 dark:text-[#30d158]">
                      {item.gain}
                    </span>
                  </div>

                  <div className="space-y-1.5">
                    <div className="flex items-center gap-3">
                      <div className="h-6 w-full overflow-hidden rounded-md bg-slate-100 dark:bg-white/[0.05]">
                        <div
                          className="flex h-full items-center rounded-md bg-slate-300/80 px-2.5 font-mono text-[11px] text-slate-700 dark:bg-white/18 dark:text-white/80"
                          style={{ width: "100%" }}
                        >
                          {item.baselineLabel}
                        </div>
                      </div>
                    </div>

                    <div className="flex items-center gap-3">
                      <div className="h-6 w-full overflow-hidden rounded-md bg-slate-100 dark:bg-white/[0.05]">
                        <div
                          className="flex h-full items-center rounded-md bg-gradient-to-r from-[#007aff] to-sky-500 px-2.5 font-mono text-[11px] font-medium text-white dark:from-[#0a84ff] dark:to-sky-400"
                          style={{ width: `${item.portusPercent}%` }}
                        >
                          {item.portusLabel}
                        </div>
                      </div>
                    </div>
                  </div>
                </div>
              ))}
            </div>

            <div className="mt-7 border-t border-slate-900/10 pt-5 dark:border-white/10">
              <a
                href={`${REPO_URL}/blob/main/benchmarks/pty-grid.md`}
                target="_blank"
                rel="noopener noreferrer"
                className="text-xs font-medium text-sky-600 transition hover:text-sky-700 dark:text-sky-300 dark:hover:text-sky-200"
              >
                查看完整基准测试报告与本地复测命令 →
              </a>
            </div>
          </div>

          {/* Keyboard Shortcuts Card */}
          <div className="rounded-2xl border border-slate-900/10 bg-white p-6 shadow-xs dark:border-white/10 dark:bg-[#10131c]/90 dark:shadow-none sm:p-8 lg:col-span-5">
            <span className="inline-block font-mono text-xs font-semibold uppercase tracking-widest text-sky-600 dark:text-sky-400">
              Keyboard First
            </span>
            <h2 className="mt-2 text-2xl font-bold tracking-tight text-slate-900 dark:text-white">
              常用快捷键
            </h2>
            <p className="mt-2 text-xs leading-relaxed text-slate-500 dark:text-white/55">
              遵循原生桌面交互直觉，高频操作无需离开键盘。
            </p>

            <div className="mt-6 divide-y divide-slate-900/8 dark:divide-white/8">
              {SHORTCUTS.map((shortcut) => (
                <div
                  key={shortcut.keys}
                  className="flex items-center justify-between gap-4 py-3.5"
                >
                  <span className="text-sm text-slate-700 dark:text-white/75">
                    {shortcut.label}
                  </span>
                  <kbd className="shrink-0 rounded-md border border-slate-900/15 bg-slate-100 px-2.5 py-1 font-mono text-xs font-medium text-slate-800 dark:border-white/15 dark:bg-white/[0.06] dark:text-white/90">
                    {shortcut.keys}
                  </kbd>
                </div>
              ))}
            </div>
          </div>
        </div>
      </div>
    </section>
  );
}
