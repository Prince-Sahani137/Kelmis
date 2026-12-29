import { useEffect, useMemo, useRef, useState } from "react";
import type { MemoryGraph, MemoryGraphNode } from "../lib/api";

interface Pos {
  x: number;
  y: number;
  vx: number;
  vy: number;
}

function hashString(s: string): number {
  let h = 2166136261;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return h >>> 0;
}

/** Deterministic force-directed layout (Fruchterman–Reingold style), computed once per graph.
 *  Deterministic because a graph that reshuffles itself every render looks broken, not cool. */
function layoutGraph(graph: MemoryGraph): Map<string, Pos> {
  const pos = new Map<string, Pos>();
  const n = graph.nodes.length;
  if (n === 0) return pos;
  const radius = Math.max(130, Math.sqrt(n) * 58);
  graph.nodes.forEach((node, i) => {
    const h = hashString(node.id);
    const angle = (i / n) * Math.PI * 2 + ((h % 100) / 100) * 0.6;
    const r = node.kind === "note" ? radius * 0.55 : radius;
    pos.set(node.id, { x: Math.cos(angle) * r, y: Math.sin(angle) * r, vx: 0, vy: 0 });
  });
  const k = Math.sqrt((radius * radius * 4) / n) * 0.85;
  const iterations = n > 160 ? 160 : 320;
  for (let it = 0; it < iterations; it++) {
    const temp = 1 - it / iterations;
    for (let i = 0; i < n; i++) {
      const a = pos.get(graph.nodes[i].id)!;
      for (let j = i + 1; j < n; j++) {
        const b = pos.get(graph.nodes[j].id)!;
        let dx = a.x - b.x;
        let dy = a.y - b.y;
        let d2 = dx * dx + dy * dy;
        if (d2 < 0.01) {
          dx = ((hashString(graph.nodes[i].id) % 7) - 3 + 0.1) * 0.5;
          dy = 0.3;
          d2 = dx * dx + dy * dy;
        }
        const d = Math.sqrt(d2);
        const f = ((k * k) / d) * temp * 0.5;
        const fx = (dx / d) * f;
        const fy = (dy / d) * f;
        a.vx += fx;
        a.vy += fy;
        b.vx -= fx;
        b.vy -= fy;
      }
    }
    for (const e of graph.edges) {
      const a = pos.get(e.from);
      const b = pos.get(e.to);
      if (!a || !b) continue;
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const d = Math.max(1, Math.sqrt(dx * dx + dy * dy));
      const f = ((d * d) / k) * temp * 0.3;
      const fx = (dx / d) * f;
      const fy = (dy / d) * f;
      a.vx += fx;
      a.vy += fy;
      b.vx -= fx;
      b.vy -= fy;
    }
    for (const node of graph.nodes) {
      const p = pos.get(node.id)!;
      p.vx += -p.x * 0.014 * temp;
      p.vy += -p.y * 0.014 * temp;
      const v = Math.sqrt(p.vx * p.vx + p.vy * p.vy);
      const maxV = 34 * temp + 1;
      if (v > maxV) {
        p.vx = (p.vx / v) * maxV;
        p.vy = (p.vy / v) * maxV;
      }
      p.x += p.vx;
      p.y += p.vy;
      p.vx *= 0.55;
      p.vy *= 0.55;
    }
  }
  return pos;
}

const KIND_COLOR: Record<string, string> = {
  note: "#bec7d7",
  category: "#8f9196",
  project: "#34d399",
  tag: "#fbbf24",
};

function nodeRadius(node: MemoryGraphNode): number {
  switch (node.kind) {
    case "category":
      return 10;
    case "project":
      return 9;
    case "tag":
      return 6;
    default:
      return 7.5;
  }
}

interface Props {
  graph: MemoryGraph;
  selectedFactId: number | null;
  onSelect: (node: MemoryGraphNode) => void;
}

export function MemoryGraphView({ graph, selectedFactId, onSelect }: Props) {
  const positions = useMemo(() => layoutGraph(graph), [graph]);
  const [transform, setTransform] = useState({ x: 0, y: 0, k: 1 });
  const [hover, setHover] = useState<string | null>(null);
  const svgRef = useRef<SVGSVGElement>(null);
  const dragRef = useRef<{ startX: number; startY: number; tx: number; ty: number } | null>(null);
  const movedRef = useRef(false);

  // Center the graph when it changes.
  useEffect(() => {
    setTransform({ x: 0, y: 0, k: 1 });
  }, [graph]);

  const selectedNodeId = selectedFactId !== null ? `note:${selectedFactId}` : null;
  const activeId = hover ?? selectedNodeId;

  const onWheel = (e: React.WheelEvent<SVGSVGElement>) => {
    e.preventDefault();
    const rect = svgRef.current?.getBoundingClientRect();
    if (!rect) return;
    const mx = e.clientX - rect.left - rect.width / 2;
    const my = e.clientY - rect.top - rect.height / 2;
    setTransform((t) => {
      const factor = e.deltaY < 0 ? 1.12 : 1 / 1.12;
      const k = Math.min(4, Math.max(0.25, t.k * factor));
      const scale = k / t.k;
      return { k, x: mx - (mx - t.x) * scale, y: my - (my - t.y) * scale };
    });
  };

  const onMouseDown = (e: React.MouseEvent<SVGSVGElement>) => {
    if (e.button !== 0) return;
    dragRef.current = { startX: e.clientX, startY: e.clientY, tx: transform.x, ty: transform.y };
    movedRef.current = false;
  };

  const onMouseMove = (e: React.MouseEvent<SVGSVGElement>) => {
    const drag = dragRef.current;
    if (!drag) return;
    const dx = e.clientX - drag.startX;
    const dy = e.clientY - drag.startY;
    if (Math.abs(dx) + Math.abs(dy) > 3) movedRef.current = true;
    setTransform((t) => ({ ...t, x: drag.tx + dx, y: drag.ty + dy }));
  };

  const endDrag = () => {
    dragRef.current = null;
  };

  if (graph.nodes.length === 0) {
    return (
      <div className="empty-state">
        <p>No memories yet. Add one on the left and it will appear in the graph.</p>
      </div>
    );
  }

  return (
    <>
      <svg
        ref={svgRef}
        viewBox="-600 -400 1200 800"
        preserveAspectRatio="xMidYMid meet"
        onWheel={onWheel}
        onMouseDown={onMouseDown}
        onMouseMove={onMouseMove}
        onMouseUp={endDrag}
        onMouseLeave={() => {
          endDrag();
          setHover(null);
        }}
      >
        <g transform={`translate(${transform.x} ${transform.y}) scale(${transform.k})`}>
          {graph.edges.map((e, i) => {
            const a = positions.get(e.from);
            const b = positions.get(e.to);
            if (!a || !b) return null;
            const highlighted = activeId !== null && (e.from === activeId || e.to === activeId);
            return (
              <line
                key={i}
                x1={a.x}
                y1={a.y}
                x2={b.x}
                y2={b.y}
                stroke={highlighted ? "rgba(34,211,238,0.75)" : "rgba(255,255,255,0.11)"}
                strokeWidth={highlighted ? 1.8 : 1}
                strokeDasharray={e.label === "links" ? "5 4" : undefined}
              />
            );
          })}
          {graph.nodes.map((node) => {
            const p = positions.get(node.id);
            if (!p) return null;
            const r = nodeRadius(node);
            const isSelected = node.id === selectedNodeId;
            const isActive = node.id === activeId;
            const isNote = node.kind === "note";
            return (
              <g
                key={node.id}
                transform={`translate(${p.x} ${p.y})`}
                style={{ cursor: isNote ? "pointer" : "default" }}
                onMouseEnter={() => setHover(node.id)}
                onMouseLeave={() => setHover((cur) => (cur === node.id ? null : cur))}
                onClick={(e) => {
                  e.stopPropagation();
                  if (!movedRef.current) onSelect(node);
                }}
              >
                {isSelected && (
                  <circle r={r + 6} fill="none" stroke="rgba(34,211,238,0.7)" strokeWidth={2} />
                )}
                <circle
                  r={r + (isActive ? 2 : 0)}
                  fill={KIND_COLOR[node.kind] ?? "#8b93a7"}
                  fillOpacity={node.kind === "note" ? 1 : 0.85}
                  stroke="rgba(11,13,20,0.9)"
                  strokeWidth={1.5}
                />
                <text
                  y={r + 13}
                  textAnchor="middle"
                  fontSize={node.kind === "note" ? 11 : 10}
                  fill={isActive ? "#ffffff" : "#b6bdd0"}
                  style={{ pointerEvents: "none", userSelect: "none" }}
                >
                  {node.label.length > 28 ? `${node.label.slice(0, 27)}…` : node.label}
                </text>
              </g>
            );
          })}
        </g>
      </svg>
      <div className="graph-legend">
        <span><i style={{ background: KIND_COLOR.note }} /> note</span>
        <span><i style={{ background: KIND_COLOR.category }} /> category</span>
        <span><i style={{ background: KIND_COLOR.project }} /> project</span>
        <span><i style={{ background: KIND_COLOR.tag }} /> wiki link</span>
        <span className="muted">drag to pan · scroll to zoom</span>
      </div>
    </>
  );
}
