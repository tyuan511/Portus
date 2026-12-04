"use client";

import { useEffect, useState } from "react";

/** Returns the id of the section currently crossing the upper part of the viewport. */
export function useActiveSection(ids: string[], lineRatio = 0.38): string {
  const [active, setActive] = useState<string>("");

  useEffect(() => {
    let frame = 0;

    function compute() {
      frame = 0;
      const line = window.innerHeight * lineRatio;
      let current = "";
      for (const id of ids) {
        const el = document.getElementById(id);
        if (!el) continue;
        if (el.getBoundingClientRect().top <= line) current = id;
      }
      const scrolledToEnd = window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 4;
      if (scrolledToEnd && ids.length > 0) current = ids[ids.length - 1];
      setActive((prev) => (prev === current ? prev : current));
    }

    function onScroll() {
      if (frame) return;
      frame = requestAnimationFrame(compute);
    }

    compute();
    window.addEventListener("scroll", onScroll, { passive: true });
    window.addEventListener("resize", onScroll);
    return () => {
      window.removeEventListener("scroll", onScroll);
      window.removeEventListener("resize", onScroll);
      if (frame) cancelAnimationFrame(frame);
    };
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [ids.join("|"), lineRatio]);

  return active;
}
