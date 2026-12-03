import { Navbar } from "./components/Navbar";
import { HeroSection } from "./components/HeroSection";
import { FeaturesSection } from "./components/FeaturesSection";
import { McpSection } from "./components/McpSection";
import { BenchmarkSection } from "./components/BenchmarkSection";
import { DownloadSection } from "./components/DownloadSection";
import { Footer } from "./components/Footer";
import { getLatestRelease } from "./data/releases";

export default async function Home() {
  const release = await getLatestRelease();
  const macosArmSize =
    release.assets.find((item) => item.id === "macos-arm64")?.sizeLabel ??
    "4.68 MiB";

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
