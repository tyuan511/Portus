import type { Metadata } from "next";
import { SiteShell } from "../components/SiteShell";
import { buildSiteMetadata } from "../data/i18n";

export const metadata: Metadata = buildSiteMetadata("zh");

export default function ChineseLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return <SiteShell locale="zh">{children}</SiteShell>;
}
