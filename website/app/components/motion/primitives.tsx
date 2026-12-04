"use client";

import {
  useEffect,
  useRef,
  useState,
  type CSSProperties,
  type PointerEvent as ReactPointerEvent,
  type ReactNode,
} from "react";
import {
  animate,
  motion,
  useInView,
  useMotionValue,
  useReducedMotion,
  useSpring,
  useTransform,
  type Variants,
} from "motion/react";

export const EASE = [0.16, 1, 0.3, 1] as const;
export const EASE_IN_OUT = [0.65, 0, 0.35, 1] as const;

export const fadeUp: Variants = {
  hidden: { opacity: 0, y: 22 },
  visible: { opacity: 1, y: 0, transition: { duration: 0.7, ease: EASE } },
};

export const fadeIn: Variants = {
  hidden: { opacity: 0 },
  visible: { opacity: 1, transition: { duration: 0.6, ease: EASE } },
};

export const scaleIn: Variants = {
  hidden: { opacity: 0, scale: 0.92 },
  visible: { opacity: 1, scale: 1, transition: { duration: 0.6, ease: EASE } },
};

export function staggerContainer(stagger = 0.08, delayChildren = 0): Variants {
  return {
    hidden: {},
    visible: { transition: { staggerChildren: stagger, delayChildren } },
  };
}

export const VIEWPORT = { once: true, amount: "some" } as const;

export function Stagger({
  children,
  className,
  stagger = 0.08,
  delay = 0,
  amount = 0.05,
  style,
}: {
  children: ReactNode;
  className?: string;
  stagger?: number;
  delay?: number;
  amount?: number | "some" | "all";
  style?: CSSProperties;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const inView = useInView(ref, { once: true, amount });
  return (
    <motion.div
      ref={ref}
      className={className}
      style={style}
      initial="hidden"
      animate={inView ? "visible" : "hidden"}
      variants={staggerContainer(stagger, delay)}
    >
      {children}
    </motion.div>
  );
}

export function Reveal({
  children,
  className,
  delay = 0,
  y = 22,
  once = true,
  style,
}: {
  children: ReactNode;
  className?: string;
  delay?: number;
  y?: number;
  once?: boolean;
  style?: CSSProperties;
}) {
  return (
    <motion.div
      className={className}
      style={style}
      initial={{ opacity: 0, y }}
      whileInView={{ opacity: 1, y: 0 }}
      viewport={{ once, amount: "some" }}
      transition={{ duration: 0.75, ease: EASE, delay }}
    >
      {children}
    </motion.div>
  );
}

export function useCountUp(
  target: number,
  start: boolean,
  { duration = 1.4, decimals = 0 }: { duration?: number; decimals?: number } = {},
): number {
  const reduce = useReducedMotion();
  const [value, setValue] = useState(0);

  useEffect(() => {
    if (!start || reduce) return;
    const controls = animate(0, target, {
      duration,
      ease: EASE,
      onUpdate: (v) => setValue(decimals > 0 ? Number(v.toFixed(decimals)) : Math.round(v)),
    });
    return () => controls.stop();
  }, [target, start, duration, decimals, reduce]);

  if (!start) return 0;
  if (reduce) return target;
  return value;
}

export function TiltCard({
  children,
  className,
  max = 5,
  scale = 1.004,
  onClick,
  id,
}: {
  children: ReactNode;
  className?: string;
  max?: number;
  scale?: number;
  onClick?: () => void;
  id?: string;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const reduce = useReducedMotion();
  const px = useMotionValue(0.5);
  const py = useMotionValue(0.5);
  const rotateX = useSpring(useTransform(py, [0, 1], [max, -max]), { stiffness: 160, damping: 18, mass: 0.4 });
  const rotateY = useSpring(useTransform(px, [0, 1], [-max, max]), { stiffness: 160, damping: 18, mass: 0.4 });

  function onPointerMove(e: ReactPointerEvent<HTMLDivElement>) {
    if (reduce || e.pointerType === "touch" || !ref.current) return;
    const rect = ref.current.getBoundingClientRect();
    px.set((e.clientX - rect.left) / rect.width);
    py.set((e.clientY - rect.top) / rect.height);
  }

  function onPointerLeave() {
    px.set(0.5);
    py.set(0.5);
  }

  return (
    <motion.div
      ref={ref}
      id={id}
      onClick={onClick}
      onPointerMove={onPointerMove}
      onPointerLeave={onPointerLeave}
      className={`preserve-3d ${className ?? ""}`}
      style={{ rotateX, rotateY, scale, transformPerspective: 1400 }}
    >
      {children}
    </motion.div>
  );
}

export function spotlightHover(e: ReactPointerEvent<HTMLElement>) {
  const el = e.currentTarget;
  const rect = el.getBoundingClientRect();
  el.style.setProperty("--mx", `${e.clientX - rect.left}px`);
  el.style.setProperty("--my", `${e.clientY - rect.top}px`);
}

export function Kbd({ children, className }: { children: ReactNode; className?: string }) {
  return (
    <kbd
      className={`inline-flex h-5 min-w-5 items-center justify-center rounded-[5px] border border-zinc-900/12 bg-white px-1 font-sans text-[10px] font-medium text-zinc-600 shadow-[0_1px_0_rgba(9,9,11,0.06)] dark:border-white/12 dark:bg-white/[0.05] dark:text-zinc-300 ${className ?? ""}`}
    >
      {children}
    </kbd>
  );
}

export function SectionHeading({
  kicker,
  title,
  desc,
  align = "left",
  dark = false,
}: {
  kicker: string;
  title: ReactNode;
  desc?: ReactNode;
  align?: "left" | "center";
  dark?: boolean;
}) {
  return (
    <Stagger
      stagger={0.08}
      className={align === "center" ? "mx-auto max-w-2xl text-center" : "max-w-2xl"}
    >
      <motion.span
        variants={fadeUp}
        className={`inline-flex items-center gap-2 font-mono text-[11px] font-medium uppercase tracking-[0.14em] ${dark ? "text-sky-400" : "text-[#0066d6] dark:text-sky-400"}`}
      >
        <span className={`inline-block h-1.5 w-1.5 rounded-full ${dark ? "bg-sky-400" : "bg-[#007aff] dark:bg-sky-400"}`} />
        {kicker}
      </motion.span>
      <motion.h2
        variants={fadeUp}
        className={"mt-3 text-3xl font-semibold tracking-[-0.03em] sm:text-[38px] sm:leading-[1.15] " + (dark ? "text-white" : "text-zinc-950 dark:text-zinc-50")}
      >
        {title}
      </motion.h2>
      {desc ? (
        <motion.p variants={fadeUp} className={"mt-3.5 text-[15px] leading-relaxed " + (dark ? "text-zinc-400" : "text-zinc-600 dark:text-zinc-400")}>
          {desc}
        </motion.p>
      ) : null}
    </Stagger>
  );
}
