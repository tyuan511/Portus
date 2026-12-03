"use client";

import {
  createContext,
  useContext,
  useEffect,
  useState,
  type ReactNode,
} from "react";

const CHINA_MIRROR_PREFIXES = [
  "https://ghfast.top/",
  "https://gh-proxy.com/",
] as const;

interface DownloadRouteContextValue {
  resolveUrl: (githubUrl: string) => string;
}

const DownloadRouteContext = createContext<DownloadRouteContextValue | null>(
  null
);

async function probeUrl(url: string, timeoutMs: number): Promise<void> {
  await fetch(url, {
    mode: "no-cors",
    cache: "no-store",
    signal: AbortSignal.timeout(timeoutMs),
  });
}

export function DownloadRouteProvider({ children }: { children: ReactNode }) {
  const [mirrorPrefix, setMirrorPrefix] = useState<string>("");

  useEffect(() => {
    let active = true;

    async function selectOptimalRoute() {
      try {
        await probeUrl("https://github.com/favicon.ico", 1500);
        if (active) setMirrorPrefix("");
        return;
      } catch {
        // GitHub direct is unreachable or slow; race domestic mirrors
      }

      try {
        const fastestMirror = await Promise.any(
          CHINA_MIRROR_PREFIXES.map(async (prefix) => {
            await probeUrl(`${prefix}https://github.com/favicon.ico`, 2500);
            return prefix;
          })
        );
        if (active) {
          setMirrorPrefix(fastestMirror);
        }
      } catch {
        if (active) {
          setMirrorPrefix(CHINA_MIRROR_PREFIXES[0]);
        }
      }
    }

    selectOptimalRoute();
    return () => {
      active = false;
    };
  }, []);

  function resolveUrl(githubUrl: string): string {
    if (!mirrorPrefix || !githubUrl.startsWith("https://")) {
      return githubUrl;
    }
    return `${mirrorPrefix}${githubUrl}`;
  }

  return (
    <DownloadRouteContext.Provider value={{ resolveUrl }}>
      {children}
    </DownloadRouteContext.Provider>
  );
}

export function useDownloadRoute() {
  const ctx = useContext(DownloadRouteContext);
  return (
    ctx ?? {
      resolveUrl: (url: string) => url,
    }
  );
}
