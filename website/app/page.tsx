import { Navbar } from "./components/Navbar";
import { HeroSection } from "./components/HeroSection";
import { FeaturesSection } from "./components/FeaturesSection";
import { McpSection } from "./components/McpSection";
import { BenchmarkSection } from "./components/BenchmarkSection";
import { DownloadSection } from "./components/DownloadSection";
import { Footer } from "./components/Footer";

export default function Home() {
  return (
    <div className="flex min-h-screen flex-col">
      <Navbar />
      <main className="flex-1">
        <HeroSection />
        <FeaturesSection />
        <McpSection />
        <BenchmarkSection />
        <DownloadSection />
      </main>
      <Footer />
    </div>
  );
}
