"use client";

import { Moon, Sun } from "lucide-react";

export function ThemeToggle() {
  function toggleTheme() {
    const root = document.documentElement;
    const isCurrentlyDark = root.classList.contains("dark");
    const nextTheme = isCurrentlyDark ? "light" : "dark";
    root.classList.toggle("dark", nextTheme === "dark");
    root.dataset.theme = nextTheme;
    try {
      localStorage.setItem("portus-theme", nextTheme);
    } catch {
      // Storage unavailable
    }
  }

  return (
    <button
      type="button"
      onClick={toggleTheme}
      aria-label="切换深色或浅色模式"
      title="切换深色 / 浅色模式"
      className="inline-flex h-9 w-9 items-center justify-center rounded-lg border border-slate-900/12 bg-slate-900/[0.04] text-slate-700 transition hover:border-slate-900/20 hover:bg-slate-900/[0.08] hover:text-slate-950 dark:border-white/12 dark:bg-white/[0.04] dark:text-white/80 dark:hover:border-white/25 dark:hover:bg-white/[0.08] dark:hover:text-white"
    >
      <Sun className="hidden h-4 w-4 dark:block" />
      <Moon className="block h-4 w-4 dark:hidden" />
    </button>
  );
}
