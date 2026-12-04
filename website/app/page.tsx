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
import {
  FALLBACK_RELEASE,
  RELEASES_LATEST_URL,
  REPO_URL,
  SITE_URL,
  type LatestReleaseData,
} from "./data/portus";
import { getLatestRelease } from "./data/releases";

const SOFTWARE_JSON_LD = {
  "@context": "https://schema.org",
  "@type": "SoftwareApplication",
  name: "Portus",
  applicationCategory: "DeveloperApplication",
  operatingSystem: "macOS, Windows, Linux",
  url: SITE_URL,
  downloadUrl: RELEASES_LATEST_URL,
  codeRepository: REPO_URL,
  license: "https://opensource.org/licenses/MIT",
  description:
    "Native, GPU-accelerated terminal, SSH & SFTP client built in Rust and GPUI — with port forwarding, Mosh, serial, and built-in MCP server for macOS, Windows & Linux.",
  image: `${SITE_URL}/opengraph-image`,
  screenshot: `${SITE_URL}/images/screenshots/terminal-dark.png`,
  sameAs: [REPO_URL],
  offers: {
    "@type": "Offer",
    price: "0",
    priceCurrency: "USD",
  },
  featureList: [
    "GPU-accelerated terminal emulator built with Rust and GPUI",
    "SSH host manager with Quick Connect, ~/.ssh/config import and multi-hop Jump Host",
    "Integrated SFTP file browser drawer",
    "Local, remote and dynamic SOCKS5 port forwarding",
    "Mosh, Telnet and Serial protocol support",
    "Built-in local stdio MCP server with per-host permissions and desktop approval",
    "Encrypted .portus-vault backup and restore",
  ],
};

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
    <>
      <script
        type="application/ld+json"
        dangerouslySetInnerHTML={{ __html: JSON.stringify(SOFTWARE_JSON_LD) }}
      />
      <MotionProvider>
        <Suspense fallback={<LandingShell release={FALLBACK_RELEASE} />}>
          <LiveLanding />
        </Suspense>
      </MotionProvider>
    </>
  );
}
