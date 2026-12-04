import { Suspense } from "react";
import { Navbar } from "./components/Navbar";
import { HeroSection } from "./components/HeroSection";
import { FeaturesSection } from "./components/FeaturesSection";
import { McpSection } from "./components/McpSection";
import { BenchmarkSection } from "./components/BenchmarkSection";
import { DownloadSection } from "./components/DownloadSection";
import { Footer } from "./components/Footer";
import { FALLBACK_RELEASE, type LatestReleaseData } from "./data/portus";
import { getLatestRelease } from "./data/releases";

function LandingShell({ release }: { release: LatestReleaseData }) {
  const macosArmSize =
    release.assets.find((item) => item.id === "macos-arm64")?.sizeLabel || "—";

  return (
    <div className="flex min-h-screen flex-col">
      <Navbar tag={release.tag} />
      <main className="flex-1">
        <HeroSection release={release} />
        <FeaturesSection macosSizeLabel={macosArmSize} />
        <McpSection />
        <BenchmarkSection />
        <DownloadSection release={release} />
      </main>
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
    <Suspense fallback={<LandingShell release={FALLBACK_RELEASE} />}>
      <LiveLanding />
    </Suspense>
  );
}
