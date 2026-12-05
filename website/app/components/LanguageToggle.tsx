"use client";

import { Globe } from "lucide-react";
import { getLocalePath, getOppositeLocale, SITE_COPY } from "../data/i18n";
import { useLocale } from "./LocaleContext";

export function LanguageToggle() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].nav;
  const targetPath = getLocalePath(getOppositeLocale(locale));

  return (
    <a
      href={targetPath}
      hrefLang={locale === "en" ? "zh-CN" : "en"}
      aria-label={copy.langAria}
      title={copy.langAria}
      className="inline-flex h-8 shrink-0 items-center gap-1 rounded-lg border border-zinc-900/10 bg-white px-2 text-xs font-medium text-zinc-700 transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white"
    >
      <Globe className="h-3.5 w-3.5 text-zinc-400" />
      <span>{copy.langLabel}</span>
    </a>
  );
}
