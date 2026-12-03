"use client";

import { useEffect, useState } from "react";
import { PlatformId } from "../data/portus";

export function useDetectedPlatform(): PlatformId | null {
  const [platform, setPlatform] = useState<PlatformId | null>(null);

  useEffect(() => {
    let active = true;

    async function detect() {
      const ua = navigator.userAgent || "";
      const plat = navigator.platform || "";

      if (/Win/i.test(plat) || /Windows/i.test(ua)) {
        if (active) setPlatform("windows-x86_64");
        return;
      }

      if (/Linux/i.test(plat) && !/Android/i.test(ua)) {
        if (active) setPlatform("linux-x86_64");
        return;
      }

      if (/Mac/i.test(plat) || /Macintosh/i.test(ua)) {
        const navWithUAData = navigator as Navigator & {
          userAgentData?: {
            getHighEntropyValues?: (hints: string[]) => Promise<{ architecture?: string }>;
          };
        };

        if (navWithUAData.userAgentData?.getHighEntropyValues) {
          try {
            const values = await navWithUAData.userAgentData.getHighEntropyValues([
              "architecture",
            ]);
            if (values.architecture === "x86") {
              if (active) setPlatform("macos-x86_64");
              return;
            }
          } catch {
            // Fall through to default Apple Silicon macOS build
          }
        }

        if (active) setPlatform("macos-arm64");
        return;
      }

      if (active) setPlatform("macos-arm64");
    }

    detect();
    return () => {
      active = false;
    };
  }, []);

  return platform;
}
