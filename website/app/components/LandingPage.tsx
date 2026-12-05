import { Suspense } from "react";
import { buildSoftwareJsonLd, type Locale } from "../data/i18n";
import { FALLBACK_RELEASE, type LatestReleaseData } from "../data/portus";
import { getLatestRelease } from "../data/releases";
import { BandwidthProvider } from "./BandwidthContext";
import { CommandPalette } from "./CommandPalette";
import { DownloadSection } from "./DownloadSection";
import { FeaturesSection } from "./FeaturesSection";
import { Footer } from "./Footer";
import { HeroSection } from "./HeroSection";
import { LocaleProvider } from "./LocaleContext";
import { McpSection } from "./McpSection";
import { Navbar } from "./Navbar";
import { PerformanceSection } from "./PerformanceSection";
import { ProtocolsSection } from "./ProtocolsSection";
import { MotionProvider } from "./motion/MotionProvider";

function LandingShell({ release, locale }: { release: LatestReleaseData; locale: Locale }) {
  return (
    <LocaleProvider locale={locale}>
      <div className="flex min-h-screen flex-col">
        <Navbar tag={release.tag} />
        <BandwidthProvider>
          <main className="flex-1">
            <HeroSection release={release} />
            <ProtocolsSection />
            <FeaturesSection />
            <PerformanceSection release={release} />
            <McpSection />
            <DownloadSection release={release} />
          </main>
          <CommandPalette release={release} />
        </BandwidthProvider>
        <Footer tag={release.tag} />
      </div>
    </LocaleProvider>
  );
}

async function LiveLanding({ locale }: { locale: Locale }) {
  const release = await getLatestRelease();
  return <LandingShell release={release} locale={locale} />;
}

export function LandingPage({ locale }: { locale: Locale }) {
  const jsonLd = buildSoftwareJsonLd(locale);
  return (
    <>
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(jsonLd) }}
      />
      <MotionProvider>
        <Suspense fallback={<LandingShell release={FALLBACK_RELEASE} locale={locale} />}>
          <LiveLanding locale={locale} />
        </Suspense>
      </MotionProvider>
    </>
  );
}
