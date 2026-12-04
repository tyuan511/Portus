import { Suspense } from "react";
import { Navbar } from "./components/Navbar";
import { HeroSection } from "./components/HeroSection";
import { ProtocolsSection } from "./components/ProtocolsSection";
import { FeaturesSection } from "./components/FeaturesSection";
import { PerformanceSection } from "./components/PerformanceSection";
import { McpSection } from "./components/McpSection";
import { DownloadSection } from "./components/DownloadSection";
import { Footer } from "./components/Footer";
import { BandwidthProvider } from "./components/BandwidthContext";
import { CommandPalette } from "./components/CommandPalette";
import { MotionProvider } from "./components/motion/MotionProvider";
import { FALLBACK_RELEASE, type LatestReleaseData } from "./data/portus";
import { getLatestRelease } from "./data/releases";

function LandingShell({ release }: { release: LatestReleaseData }) {
  return (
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
  );
}

async function LiveLanding() {
  const release = await getLatestRelease();
  return <LandingShell release={release} />;
}

export default function Home() {
  return (
    <MotionProvider>
      <Suspense fallback={<LandingShell release={FALLBACK_RELEASE} />}>
        <LiveLanding />
      </Suspense>
    </MotionProvider>
  );
}
