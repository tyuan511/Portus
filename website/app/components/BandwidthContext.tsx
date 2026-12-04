"use client";

import { createContext, useCallback, useContext, useSyncExternalStore, type ReactNode } from "react";
import { BANDWIDTH_OPTIONS_MBPS } from "../data/portus";

const STORAGE_KEY = "portus-bandwidth";
const CHANGE_EVENT = "portus-bandwidth-change";
const DEFAULT_MBPS = 100;

interface BandwidthContextValue {
  mbps: number;
  setMbps: (next: number) => void;
}

const BandwidthContext = createContext<BandwidthContextValue>({
  mbps: DEFAULT_MBPS,
  setMbps: () => {},
});

function subscribe(callback: () => void) {
  window.addEventListener("storage", callback);
  window.addEventListener(CHANGE_EVENT, callback);
  return () => {
    window.removeEventListener("storage", callback);
    window.removeEventListener(CHANGE_EVENT, callback);
  };
}

function readStored(): number | null {
  try {
    const raw = window.localStorage.getItem(STORAGE_KEY);
    if (!raw) return null;
    const value = Number(raw);
    return Number.isFinite(value) && value > 0 ? value : null;
  } catch {
    return null;
  }
}

export function BandwidthProvider({ children }: { children: ReactNode }) {
  const stored = useSyncExternalStore(subscribe, readStored, () => null);

  const setMbps = useCallback((next: number) => {
    try {
      window.localStorage.setItem(STORAGE_KEY, String(next));
    } catch {
      // localStorage unavailable
    }
    window.dispatchEvent(new Event(CHANGE_EVENT));
  }, []);

  const value = { mbps: stored ?? DEFAULT_MBPS, setMbps };

  return <BandwidthContext.Provider value={value}>{children}</BandwidthContext.Provider>;
}

export function useBandwidth() {
  return useContext(BandwidthContext);
}

export { BANDWIDTH_OPTIONS_MBPS };
