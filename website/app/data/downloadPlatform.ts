import type { PlatformId } from "./portus.ts";

interface PlatformNavigator {
  userAgent: string;
  platform: string;
  maxTouchPoints: number;
  userAgentData?: {
    mobile?: boolean;
    getHighEntropyValues?: (hints: string[]) => Promise<{
      architecture?: string;
      bitness?: string;
    }>;
  };
}

export async function detectDownloadPlatform(nav: PlatformNavigator): Promise<PlatformId | null> {
  const { userAgent, platform, userAgentData } = nav;
  if (userAgentData?.mobile || /Android|iPhone|iPad|iPod|CrOS/i.test(userAgent)) {
    return null;
  }

  const isMac = /^Mac/i.test(platform) || /Macintosh/i.test(userAgent);
  // iPadOS can advertise a desktop Mac user agent.
  if (isMac && nav.maxTouchPoints > 1) return null;

  // Reduced browser identifiers such as MacIntel or Windows NT can be the
  // same on different CPUs. Without explicit architecture hints, let users choose.
  try {
    const hints = await userAgentData?.getHighEntropyValues?.(["architecture", "bitness"]);
    if (hints?.bitness !== "64") return null;

    if (isMac) {
      if (hints.architecture === "arm") return "macos-arm64";
      if (hints.architecture === "x86") return "macos-x86_64";
    }
    if (hints.architecture === "x86") {
      if (/^Win/i.test(platform) || /Windows NT/i.test(userAgent)) return "windows-x86_64";
      if (/^Linux/i.test(platform) || /\bLinux\b/i.test(userAgent)) return "linux-x86_64";
    }
  } catch {
    // Some browsers restrict client hints; keep manual selection as the default.
  }
  return null;
}
