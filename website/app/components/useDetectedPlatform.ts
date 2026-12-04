"use client";

import { useEffect, useState } from "react";
import { detectDownloadPlatform } from "../data/downloadPlatform";
import type { PlatformId } from "../data/portus";

export function useDetectedPlatform(): PlatformId | null {
  const [platform, setPlatform] = useState<PlatformId | null>(null);

  useEffect(() => {
    let active = true;
    void detectDownloadPlatform(navigator).then((detected) => {
      if (active) setPlatform(detected);
    });
    return () => {
      active = false;
    };
  }, []);

  return platform;
}
