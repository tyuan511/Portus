import type { Metadata } from "next";
import { SiteShell } from "../components/SiteShell";
import { buildSiteMetadata } from "../data/i18n";

export const metadata: Metadata = buildSiteMetadata("en");

export default function EnglishLayout({
  children,
}: Readonly<{
  children: React.ReactNode;
}>) {
  return <SiteShell locale="en">{children}</SiteShell>;
}
