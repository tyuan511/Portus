"use client";

import { useState } from "react";
import Image from "next/image";
import { ArrowUpRight, Download } from "lucide-react";
import { motion, useMotionValueEvent, useScroll, useSpring } from "motion/react";
import { SITE_COPY } from "../data/i18n";
import { REPO_URL } from "../data/portus";
import { LanguageToggle } from "./LanguageToggle";
import { useLocale } from "./LocaleContext";
import { ThemeToggle } from "./ThemeToggle";
import { useActiveSection } from "./useActiveSection";

const SECTION_IDS = ["showcase", "protocols", "features", "performance", "mcp", "download"];

export function Navbar({ tag }: { tag: string }) {
  const locale = useLocale();
  const copy = SITE_COPY[locale].nav;
  const [hidden, setHidden] = useState(false);
  const [scrolled, setScrolled] = useState(false);
  const active = useActiveSection(SECTION_IDS);
  const { scrollY, scrollYProgress } = useScroll();
  const progress = useSpring(scrollYProgress, { stiffness: 220, damping: 40, mass: 0.4 });

  useMotionValueEvent(scrollY, "change", (y) => {
    const previous = scrollY.getPrevious() ?? 0;
    setHidden(y > previous && y > 200);
    setScrolled(y > 8);
  });

  return (
    <motion.header
      initial={{ y: -12, opacity: 0 }}
      animate={{ y: hidden ? "-100%" : 0, opacity: 1 }}
      transition={{ duration: 0.35, ease: [0.16, 1, 0.3, 1] }}
      className={`sticky top-0 z-50 border-b backdrop-blur-xl transition-colors ${
        scrolled
          ? "border-zinc-900/[0.07] bg-white/80 dark:border-white/[0.08] dark:bg-[#07090e]/80"
          : "border-transparent bg-[#fafafa]/70 dark:bg-[#07090e]/70"
      }`}
    >
      <div className="mx-auto flex h-15 max-w-6xl items-center justify-between px-4 sm:px-6 lg:px-8">
        <a href="#top" className="group flex items-center gap-2.5" aria-label={copy.homeAria}>
          <motion.span
            whileHover={{ rotate: -5, scale: 1.05 }}
            transition={{ type: "spring", stiffness: 400, damping: 18 }}
          >
            <Image
              src="/images/logo.png"
              alt={copy.logoAlt}
              width={28}
              height={28}
              className="h-7 w-7 rounded-[8px] shadow-xs"
            />
          </motion.span>
          <span className="text-[16px] font-semibold tracking-tight text-zinc-950 dark:text-white">
            Portus
          </span>
          <span className="rounded-full border border-zinc-900/10 bg-zinc-900/[0.04] px-2 py-0.5 font-mono text-[10.5px] font-medium text-zinc-600 dark:border-white/10 dark:bg-white/[0.05] dark:text-zinc-400">
            {tag}
          </span>
        </a>

        <nav className="hidden items-center gap-0.5 text-[13px] font-medium md:flex" aria-label={copy.navAria}>
          {copy.links.map((link) => {
            const isActive = active === link.id;
            return (
              <a
                key={link.href}
                href={link.href}
                className={`relative rounded-lg px-3 py-1.5 transition-colors ${
                  isActive
                    ? "text-zinc-950 dark:text-white"
                    : "text-zinc-500 hover:text-zinc-950 dark:text-zinc-400 dark:hover:text-white"
                }`}
              >
                {isActive ? (
                  <motion.span
                    layoutId="nav-active"
                    className="absolute inset-0 rounded-lg bg-zinc-900/[0.05] dark:bg-white/[0.07]"
                    transition={{ type: "spring", stiffness: 380, damping: 32 }}
                  />
                ) : null}
                <span className="relative">{link.label}</span>
              </a>
            );
          })}
        </nav>

        <div className="flex items-center gap-2">
          <LanguageToggle />
          <ThemeToggle />
          <a
            href={REPO_URL}
            target="_blank"
            rel="noopener noreferrer"
            className="hidden h-8 shrink-0 items-center gap-1 rounded-lg border border-zinc-900/10 bg-white px-2.5 text-xs font-medium text-zinc-700 transition hover:border-zinc-900/20 hover:text-zinc-950 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:border-white/20 dark:hover:text-white sm:inline-flex"
          >
            <span>{copy.github}</span>
            <ArrowUpRight className="h-3.5 w-3.5 text-zinc-400" />
          </a>
          <a
            href="#download"
            className="inline-flex h-8 shrink-0 items-center gap-1.5 rounded-lg bg-[#007aff] px-3 text-xs font-medium text-white shadow-xs transition hover:bg-[#005fcc] dark:bg-[#0a84ff] dark:text-white dark:hover:bg-[#2994ff]"
          >
            <Download className="h-3.5 w-3.5" />
            <span>{copy.download}</span>
          </a>
        </div>
      </div>
      <motion.div
        aria-hidden
        className="absolute inset-x-0 bottom-0 h-px origin-left bg-[#007aff]/70 dark:bg-sky-400/70"
        style={{ scaleX: progress }}
      />
    </motion.header>
  );
}
