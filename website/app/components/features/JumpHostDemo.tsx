"use client";

import { useCallback, useMemo, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { AnimatePresence, motion } from "motion/react";
import { Copy, Check, ZoomIn, ZoomOut, Route } from "lucide-react";
import { SITE_COPY } from "../../data/i18n";
import { useLocale } from "../LocaleContext";
import { EASE } from "../motion/primitives";

interface Row {
  name: string;
  tag: string;
  highlight?: boolean;
}

interface Node {
  id: string;
  x: number;
  y: number;
  rows: Row[];
}

interface Edge {
  from: string;
  to: string;
  socks?: boolean;
}

const W = 152;
const HEADER = 22;
const ROW = 16;

const INITIAL_NODES: Node[] = [
  {
    id: "local-portus",
    x: 16,
    y: 118,
    rows: [
      { name: "russh engine", tag: "LOCAL" },
      { name: "Ed25519 vault", tag: "KEY", highlight: true },
      { name: "127.0.0.1:5432", tag: "-L" },
    ],
  },
  {
    id: "bastion-hk",
    x: 232,
    y: 44,
    rows: [
      { name: "47.242.19.88", tag: "JUMP", highlight: true },
      { name: "port 2222", tag: "SSH" },
      { name: "socks5 :1080", tag: "-D" },
    ],
  },
  {
    id: "prod-api-01",
    x: 458,
    y: 28,
    rows: [
      { name: "10.0.14.21", tag: "VPC" },
      { name: "portus-api", tag: ":8443", highlight: true },
      { name: "SFTP + Docker", tag: "OK" },
    ],
  },
  {
    id: "prod-db-primary",
    x: 458,
    y: 204,
    rows: [
      { name: "10.0.14.32", tag: "VPC" },
      { name: "postgres", tag: ":5432", highlight: true },
      { name: "private only", tag: "TLS" },
    ],
  },
  {
    id: "dev-gpu-node",
    x: 232,
    y: 224,
    rows: [
      { name: "192.168.50.18", tag: "MOSH", highlight: true },
      { name: "UDP 60001", tag: "ROAM" },
    ],
  },
];

const EDGES: Edge[] = [
  { from: "local-portus", to: "bastion-hk" },
  { from: "bastion-hk", to: "prod-api-01" },
  { from: "bastion-hk", to: "prod-db-primary" },
  { from: "local-portus", to: "dev-gpu-node", socks: true },
  { from: "local-portus", to: "prod-db-primary", socks: true },
];

const VB = { w: 640, h: 336 };

function nodeHeight(node: Node) {
  return HEADER + node.rows.length * ROW;
}

function port(node: Node, side: "left" | "right") {
  return { x: node.x + (side === "right" ? W : 0), y: node.y + nodeHeight(node) / 2 };
}

function edgePath(nodes: Node[], edge: Edge) {
  const from = nodes.find((n) => n.id === edge.from);
  const to = nodes.find((n) => n.id === edge.to);
  if (!from || !to) return "";
  const toIsRight = to.x >= from.x;
  const a = port(from, toIsRight ? "right" : "left");
  const b = port(to, toIsRight ? "left" : "right");
  const dx = Math.max(48, Math.abs(b.x - a.x) / 2);
  return `M ${a.x} ${a.y} C ${a.x + (toIsRight ? dx : -dx)} ${a.y}, ${b.x - (toIsRight ? dx : -dx)} ${b.y}, ${b.x} ${b.y}`;
}

function clamp(v: number, min: number, max: number) {
  return Math.min(max, Math.max(min, v));
}

const SSH_CONFIG = `Host bastion-hk
  HostName 47.242.19.88
  Port 2222
  User ops
  DynamicForward 127.0.0.1:1080

Host prod-api-01
  HostName 10.0.14.21
  User deploy
  ProxyJump bastion-hk
  LocalForward 5432 10.0.14.32:5432`;

export function JumpHostDemo() {
  const locale = useLocale();
  const copy = SITE_COPY[locale].jumpHost;
  const [nodes, setNodes] = useState<Node[]>(INITIAL_NODES);
  const [hover, setHover] = useState<string | null>(null);
  const [dragging, setDragging] = useState<string | null>(null);
  const [showTunnels, setShowTunnels] = useState(true);
  const [zoom, setZoom] = useState(1);
  const [copied, setCopied] = useState(false);
  const svgRef = useRef<SVGSVGElement>(null);
  const dragRef = useRef<{ id: string; sx: number; sy: number; ox: number; oy: number } | null>(null);

  const adjacency = useMemo(() => {
    const map = new Map<string, Set<string>>();
    EDGES.forEach((e) => {
      if (e.socks && !showTunnels) return;
      if (!map.has(e.from)) map.set(e.from, new Set());
      if (!map.has(e.to)) map.set(e.to, new Set());
      map.get(e.from)!.add(e.to);
      map.get(e.to)!.add(e.from);
    });
    return map;
  }, [showTunnels]);

  const related = useMemo(() => {
    if (!hover) return null;
    return new Set<string>([hover, ...(adjacency.get(hover) ?? [])]);
  }, [hover, adjacency]);

  const visibleEdges = EDGES.filter((e) => !e.socks || showTunnels);

  const onPointerDown = (node: Node) => (e: ReactPointerEvent<SVGGElement>) => {
    if (e.button !== 0) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    dragRef.current = { id: node.id, sx: e.clientX, sy: e.clientY, ox: node.x, oy: node.y };
    setDragging(node.id);
  };

  const onPointerMove = (e: ReactPointerEvent<SVGGElement>) => {
    const d = dragRef.current;
    if (!d || !svgRef.current) return;
    const rect = svgRef.current.getBoundingClientRect();
    const scale = VB.w / rect.width / zoom;
    const nx = clamp(d.ox + (e.clientX - d.sx) * scale, -8, VB.w - W + 8);
    const ny = clamp(d.oy + (e.clientY - d.sy) * scale, -4, VB.h - 64);
    setNodes((prev) => prev.map((n) => (n.id === d.id ? { ...n, x: nx, y: ny } : n)));
  };

  const onPointerUp = () => {
    dragRef.current = null;
    setDragging(null);
  };

  const copyConfig = useCallback(async () => {
    try {
      await navigator.clipboard.writeText(SSH_CONFIG);
      setCopied(true);
      setTimeout(() => setCopied(false), 1600);
    } catch {
      // clipboard unavailable
    }
  }, []);

  return (
    <div className="flex h-full flex-col gap-2">
      <div className="flex items-center gap-1.5">
        <button
          type="button"
          onClick={() => setZoom((z) => clamp(z - 0.15, 0.7, 1.45))}
          aria-label={copy.zoomOutAria}
          className="flex h-7 w-7 items-center justify-center rounded-md border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10"
        >
          <ZoomOut className="h-3.5 w-3.5" />
        </button>
        <span className="w-10 text-center font-mono text-[11px] text-zinc-500 dark:text-zinc-400">
          {Math.round(zoom * 100)}%
        </span>
        <button
          type="button"
          onClick={() => setZoom((z) => clamp(z + 0.15, 0.7, 1.45))}
          aria-label={copy.zoomInAria}
          className="flex h-7 w-7 items-center justify-center rounded-md border border-zinc-900/10 bg-white text-zinc-600 transition hover:bg-zinc-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10"
        >
          <ZoomIn className="h-3.5 w-3.5" />
        </button>
        <button
          type="button"
          onClick={() => setShowTunnels((v) => !v)}
          aria-pressed={showTunnels}
          className={`ml-1 inline-flex items-center gap-1 rounded-md border px-2 py-1 text-[11px] font-medium transition ${
            showTunnels
              ? "border-sky-600/35 bg-sky-500/10 text-[#0066d6] dark:border-sky-400/35 dark:text-sky-300"
              : "border-zinc-900/10 bg-white text-zinc-600 hover:bg-zinc-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300"
          }`}
        >
          <Route className="h-3 w-3" />
          {copy.tunnels}
        </button>
        <button
          type="button"
          onClick={copyConfig}
          className="ml-auto inline-flex items-center gap-1 rounded-md border border-zinc-900/10 bg-white px-2 py-1 text-[11px] font-medium text-zinc-600 transition hover:bg-zinc-50 dark:border-white/10 dark:bg-white/[0.04] dark:text-zinc-300 dark:hover:bg-white/10"
        >
          {copied ? <Check className="h-3 w-3 text-emerald-500" /> : <Copy className="h-3 w-3" />}
          {copied ? copy.copied : copy.sshConfig}
        </button>
      </div>

      <div className="relative min-h-[246px] flex-1 overflow-hidden rounded-xl border border-zinc-900/[0.08] bg-zinc-50/70 dark:border-white/[0.08] dark:bg-[#07090e]">
        <div className="bg-dot-grid pointer-events-none absolute inset-0 opacity-70" />
        <svg
          ref={svgRef}
          viewBox={`0 0 ${VB.w} ${VB.h}`}
          className="relative h-full w-full touch-none select-none"
          style={{ cursor: dragging ? "grabbing" : "default" }}
          role="img"
          aria-label={copy.svgAria}
        >
          <defs>
            <marker
              id="pt-arrow"
              viewBox="0 0 10 10"
              refX="9"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto-start-reverse"
            >
              <path d="M 0 0 L 10 5 L 0 10 z" className="fill-slate-400 dark:fill-slate-500" />
            </marker>
            <marker
              id="pt-arrow-active"
              viewBox="0 0 10 10"
              refX="9"
              refY="5"
              markerWidth="7"
              markerHeight="7"
              orient="auto-start-reverse"
            >
              <path d="M 0 0 L 10 5 L 0 10 z" className="fill-[#007aff] dark:fill-sky-400" />
            </marker>
          </defs>
          <g style={{ transform: `scale(${zoom})`, transformOrigin: `${VB.w / 2}px ${VB.h / 2}px` }}>
            {visibleEdges.map((edge) => {
              const d = edgePath(nodes, edge);
              const isActive = hover && (edge.from === hover || edge.to === hover);
              const dim = related && !(edge.from === hover || edge.to === hover);
              return (
                <motion.path
                  key={`${edge.from}-${edge.to}`}
                  d={d}
                  fill="none"
                  strokeWidth={isActive ? 2 : 1.3}
                  strokeDasharray={edge.socks ? "4 4" : undefined}
                  markerEnd={isActive ? "url(#pt-arrow-active)" : "url(#pt-arrow)"}
                  className={
                    isActive
                      ? "stroke-[#007aff] dark:stroke-sky-400"
                      : edge.socks
                        ? "stroke-violet-400 dark:stroke-violet-500/80"
                        : "stroke-slate-400 dark:stroke-slate-500"
                  }
                  initial={{ pathLength: 0 }}
                  animate={{ pathLength: 1, opacity: dim ? 0.15 : 1 }}
                  transition={{ pathLength: { duration: 0.9, ease: EASE, delay: 0.2 }, opacity: { duration: 0.2 } }}
                />
              );
            })}
            {nodes.map((node) => {
              const dim = related && !related.has(node.id);
              const isActive = hover === node.id;
              const isDragging = dragging === node.id;
              return (
                <g
                  key={node.id}
                  transform={`translate(${node.x} ${node.y})`}
                  onPointerDown={onPointerDown(node)}
                  onPointerMove={onPointerMove}
                  onPointerUp={onPointerUp}
                  onPointerCancel={onPointerUp}
                  onPointerEnter={() => setHover(node.id)}
                  onPointerLeave={() => setHover((h) => (h === node.id ? null : h))}
                  className="cursor-grab"
                  style={{ cursor: isDragging ? "grabbing" : "grab" }}
                >
                  <motion.g
                    animate={{ opacity: dim ? 0.25 : 1 }}
                    transition={{ duration: 0.2 }}
                    initial={{ opacity: 0, y: 8 }}
                    whileHover={{ scale: 1.02 }}
                  >
                    <rect
                      x={-2}
                      y={-2}
                      width={W + 4}
                      height={nodeHeight(node) + 4}
                      rx={7}
                      className={
                        isActive
                          ? "fill-white stroke-[#007aff] dark:fill-[#151c2c] dark:stroke-sky-400"
                          : "fill-white stroke-slate-900/15 dark:fill-[#151c2c] dark:stroke-white/15"
                      }
                      strokeWidth={isActive ? 1.6 : 1}
                    />
                    <rect
                      x={0}
                      y={0}
                      width={W}
                      height={HEADER}
                      rx={6}
                      className={isActive ? "fill-[#007aff] dark:fill-sky-500" : "fill-slate-700 dark:fill-slate-600"}
                    />
                    <rect
                      x={0}
                      y={HEADER - 6}
                      width={W}
                      height={6}
                      className={isActive ? "fill-[#007aff] dark:fill-sky-500" : "fill-slate-700 dark:fill-slate-600"}
                    />
                    <text x={8} y={15} fontSize={10.5} fontWeight={700} className="fill-white">
                      {node.id}
                    </text>
                    {node.rows.map((row, i) => (
                      <g key={row.name}>
                        <rect
                          x={0}
                          y={HEADER + i * ROW}
                          width={W}
                          height={ROW}
                          className={i % 2 ? "fill-slate-50 dark:fill-white/[0.03]" : "fill-white dark:fill-[#151c2c]"}
                        />
                        <text
                          x={8}
                          y={HEADER + i * ROW + 11.5}
                          fontSize={9.5}
                          className={
                            row.highlight
                              ? "fill-sky-700 dark:fill-sky-300"
                              : "fill-slate-600 dark:fill-slate-300"
                          }
                          fontWeight={row.highlight ? 600 : 500}
                        >
                          {row.name}
                        </text>
                        <text
                          x={W - 8}
                          y={HEADER + i * ROW + 11.5}
                          fontSize={8.5}
                          textAnchor="end"
                          className={row.highlight ? "fill-sky-600 dark:fill-sky-400" : "fill-slate-400 dark:fill-slate-500"}
                        >
                          {row.tag}
                        </text>
                      </g>
                    ))}
                  </motion.g>
                </g>
              );
            })}
          </g>
        </svg>
        <AnimatePresence>
          {dragging ? (
            <motion.span
              key={dragging}
              initial={{ opacity: 0, y: 4 }}
              animate={{ opacity: 1, y: 0 }}
              exit={{ opacity: 0 }}
              className="pointer-events-none absolute left-2 top-2 rounded-md bg-[#007aff] px-1.5 py-0.5 font-mono text-[10px] text-white shadow"
            >
              {copy.draggingPrefix} {dragging} {copy.draggingSuffix}
            </motion.span>
          ) : null}
        </AnimatePresence>
        <span className="pointer-events-none absolute bottom-2 right-2 rounded-md bg-white/85 px-2 py-0.5 text-[10px] text-zinc-500 backdrop-blur dark:bg-[#0e131d]/85 dark:text-zinc-400">
          {copy.hint}
        </span>
      </div>
    </div>
  );
}
