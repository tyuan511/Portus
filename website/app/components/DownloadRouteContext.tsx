"use client";

import {
  createContext,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";

export type DownloadRouteId = "direct" | "ghfast" | "ghproxy";
export type DownloadRouteMode = "auto" | DownloadRouteId;

export interface DownloadRouteOption {
  id: DownloadRouteId;
  label: string;
  shortLabel: string;
  prefix: string;
}

export const DOWNLOAD_ROUTES: Record<DownloadRouteId, DownloadRouteOption> = {
  direct: {
    id: "direct",
    label: "GitHub 官方直连",
    shortLabel: "GitHub 直连",
    prefix: "",
  },
  ghfast: {
    id: "ghfast",
    label: "ghfast.top 国内加速",
    shortLabel: "ghfast.top 加速",
    prefix: "https://ghfast.top/",
  },
  ghproxy: {
    id: "ghproxy",
    label: "gh-proxy.com 镜像",
    shortLabel: "gh-proxy 镜像",
    prefix: "https://gh-proxy.com/",
  },
};

interface DownloadRouteContextValue {
  mode: DownloadRouteMode;
  setMode: (mode: DownloadRouteMode) => void;
  activeRoute: DownloadRouteId;
  detectedRoute: DownloadRouteId;
  probing: boolean;
  resolveUrl: (githubUrl: string) => string;
}

const DownloadRouteContext = createContext<DownloadRouteContextValue | null>(null);

export function DownloadRouteProvider({ children }: { children: ReactNode }) {
  const [mode, setMode] = useState<DownloadRouteMode>("auto");
  const [detectedRoute, setDetectedRoute] = useState<DownloadRouteId>("direct");
  const [probing, setProbing] = useState<boolean>(true);

  useEffect(() => {
    let active = true;

    async function probeGitHub() {
      try {
        await fetch("https://github.com/favicon.ico", {
          mode: "no-cors",
          cache: "no-store",
          signal: AbortSignal.timeout(2500),
        });
        if (active) {
          setDetectedRoute("direct");
        }
      } catch {
        if (active) {
          setDetectedRoute("ghfast");
        }
      } finally {
        if (active) {
          setProbing(false);
        }
      }
    }

    probeGitHub();
    return () => {
      active = false;
    };
  }, []);

  const activeRoute: DownloadRouteId = mode === "auto" ? detectedRoute : mode;
  const prefix = DOWNLOAD_ROUTES[activeRoute].prefix;

  function resolveUrl(githubUrl: string): string {
    if (!prefix || !githubUrl.startsWith("https://")) {
      return githubUrl;
    }
    return `${prefix}${githubUrl}`;
  }

  return (
    <DownloadRouteContext.Provider
      value={{
        mode,
        setMode,
        activeRoute,
        detectedRoute,
        probing,
        resolveUrl,
      }}
    >
      {children}
    </DownloadRouteContext.Provider>
  );
}

export function useDownloadRoute() {
  const ctx = useContext(DownloadRouteContext);
  if (!ctx) {
    return {
      mode: "auto" as DownloadRouteMode,
      setMode: () => {},
      activeRoute: "direct" as DownloadRouteId,
      detectedRoute: "direct" as DownloadRouteId,
      probing: false,
      resolveUrl: (url: string) => url,
    };
  }
  return ctx;
}
