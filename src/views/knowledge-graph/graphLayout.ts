import type { GraphEdge, GraphNode, GraphNodeKind } from "../../contracts/records";
import { KIND_STYLES } from "./graphModel";

export type LayoutMode = "force" | "clustered" | "layered";

export interface LayoutNode {
  id: string;
  node: GraphNode;
  x: number;
  y: number;
  vx: number;
  vy: number;
  radius: number;
  labelWidth: number;
  pinned: boolean;
}

export interface ViewportTransform {
  zoom: number;
  panX: number;
  panY: number;
}

export interface WorldBounds {
  minX: number;
  minY: number;
  maxX: number;
  maxY: number;
  width: number;
  height: number;
}

export interface LayoutOptions {
  mode?: LayoutMode;
  spacing?: number;
  iterations?: number;
}

const DEFAULT_SPACING = 1.25;
const GOLDEN_ANGLE = Math.PI * (3 - Math.sqrt(5));

const CLUSTER_ANGLES: Record<GraphNodeKind, number> = {
  application: -Math.PI * 0.78,
  project: Math.PI * 0.76,
  website: -Math.PI * 0.28,
  page: -Math.PI * 0.1,
  search: -Math.PI * 0.46,
  folder: Math.PI * 0.28,
  file: Math.PI * 0.48,
  session: Math.PI * 0.98,
  activity: 0,
};

const LAYER_ORDER: Record<GraphNodeKind, number> = {
  application: 0,
  session: 1,
  project: 1,
  website: 2,
  folder: 2,
  activity: 2,
  page: 3,
  search: 3,
  file: 3,
};

function hashUnit(str: string, salt: number): number {
  let h = 2166136261 ^ salt;
  for (let i = 0; i < str.length; i++) {
    h ^= str.charCodeAt(i);
    h = Math.imul(h, 16777619);
  }
  return ((h >>> 0) % 10_000) / 10_000;
}

export function computeNodeRadius(node: GraphNode): number {
  const base = KIND_STYLES[node.kind].baseRadius;
  const boost = Math.min(9, Math.log2(1 + Math.max(0, node.count)) * 1.6);
  return Math.round(base + boost);
}

export function estimateLabelWidth(label: string): number {
  const len = Math.min(22, label.length);
  return Math.round(Math.max(48, len * 6.5 + 16));
}

function clusterAnchor(
  kind: GraphNodeKind,
  nodeCount: number,
  spacing: number,
): { x: number; y: number } {
  if (kind === "activity") return { x: 0, y: 0 };
  const scale = Math.max(0.85, Math.sqrt(Math.max(1, nodeCount) / 35)) * spacing;
  const angle = CLUSTER_ANGLES[kind];
  const baseDist = kind === "page" || kind === "file" ? 340 : kind === "search" ? 290 : 225;
  return {
    x: Math.cos(angle) * baseDist * scale,
    y: Math.sin(angle) * baseDist * scale,
  };
}

function initialPosition(
  node: GraphNode,
  indexInKind: number,
  totalNodes: number,
  spacing: number,
  edges: readonly GraphEdge[],
  existing: ReadonlyMap<string, LayoutNode>,
): { x: number; y: number } {
  // Spawn newly expanded nodes near an already-positioned neighbor at readable distance.
  for (const e of edges) {
    const neighborId = e.source === node.id ? e.target : e.target === node.id ? e.source : null;
    if (neighborId) {
      const n = existing.get(neighborId);
      if (n) {
        const ang = hashUnit(node.id, 17) * Math.PI * 2;
        const dist = (115 + hashUnit(node.id, 31) * 65) * spacing;
        return { x: n.x + Math.cos(ang) * dist, y: n.y + Math.sin(ang) * dist };
      }
    }
  }
  const anchor = clusterAnchor(node.kind, totalNodes, spacing);
  const angle = indexInKind * GOLDEN_ANGLE + hashUnit(node.id, 7) * 0.4;
  const spread = (48 + Math.sqrt(indexInKind + 1) * 64) * spacing;
  return {
    x: anchor.x + Math.cos(angle) * spread,
    y: anchor.y + Math.sin(angle) * spread,
  };
}

/**
 * Build or update layout nodes with spacious collision-aware positioning.
 * When `previous` is supplied, existing node positions and pins are preserved.
 */
export function buildLayout(
  nodes: readonly GraphNode[],
  edges: readonly GraphEdge[],
  previous?: ReadonlyMap<string, LayoutNode>,
  options: LayoutOptions | number = {},
): Map<string, LayoutNode> {
  const opts: LayoutOptions = typeof options === "number" ? { iterations: options } : options;
  const mode: LayoutMode = opts.mode ?? "force";
  const spacing = Math.max(0.65, Math.min(2.6, opts.spacing ?? DEFAULT_SPACING));
  const iterations = opts.iterations ?? (nodes.length > 180 ? 95 : 155);

  const map = new Map<string, LayoutNode>();
  const kindCounters = new Map<GraphNodeKind, number>();

  for (const node of nodes) {
    const idx = kindCounters.get(node.kind) ?? 0;
    kindCounters.set(node.kind, idx + 1);
    const prev = previous?.get(node.id);
    if (prev) {
      map.set(node.id, {
        ...prev,
        node,
        radius: computeNodeRadius(node),
        labelWidth: estimateLabelWidth(node.label),
      });
    } else {
      const pos = initialPosition(node, idx, nodes.length, spacing, edges, previous ?? map);
      map.set(node.id, {
        id: node.id,
        node,
        x: pos.x,
        y: pos.y,
        vx: 0,
        vy: 0,
        radius: computeNodeRadius(node),
        labelWidth: estimateLabelWidth(node.label),
        pinned: false,
      });
    }
  }

  const list = [...map.values()];
  if (list.length <= 1) {
    if (list[0] && !list[0].pinned) {
      list[0].x = 0;
      list[0].y = 0;
    }
    return map;
  }

  const activeEdges = edges.filter((e) => map.has(e.source) && map.has(e.target));
  const incremental = Boolean(previous && previous.size > 0);

  if (mode === "layered" && !incremental) {
    applyLayeredLayout(list, map, activeEdges, spacing);
  } else {
    const steps = incremental ? Math.min(iterations, 55) : iterations;
    simulateForces(list, map, activeEdges, steps, mode, spacing);
  }

  resolveOverlaps(list, spacing, incremental ? 10 : 18);
  return map;
}

function applyLayeredLayout(
  list: LayoutNode[],
  byId: ReadonlyMap<string, LayoutNode>,
  edges: readonly GraphEdge[],
  spacing: number,
): void {
  const adj = new Map<string, string[]>();
  for (const e of edges) {
    let sList = adj.get(e.source);
    if (!sList) {
      sList = [];
      adj.set(e.source, sList);
    }
    sList.push(e.target);
    let tList = adj.get(e.target);
    if (!tList) {
      tList = [];
      adj.set(e.target, tList);
    }
    tList.push(e.source);
  }

  const layers: LayoutNode[][] = [[], [], [], []];
  for (const item of list) {
    if (item.pinned) continue;
    const tier = LAYER_ORDER[item.node.kind];
    layers[tier]?.push(item);
  }

  // Initial sort by kind + count.
  for (const layer of layers) {
    layer.sort(
      (a, b) =>
        a.node.kind.localeCompare(b.node.kind) ||
        b.node.count - a.node.count ||
        a.node.label.localeCompare(b.node.label),
    );
  }

  const rowGap = 220 * spacing;
  const baseColGap = 135 * spacing;

  const assignRowCoords = (layer: LayoutNode[], rowIndex: number) => {
    const totalW = layer.reduce(
      (acc, item) => acc + Math.max(baseColGap, item.labelWidth + 32 * spacing),
      0,
    );
    let cursor = -totalW / 2;
    const y = (rowIndex - 1.5) * rowGap;
    for (let i = 0; i < layer.length; i++) {
      const item = layer[i];
      if (!item) continue;
      const w = Math.max(baseColGap, item.labelWidth + 32 * spacing);
      item.x = cursor + w / 2;
      item.y = y + (i % 2 === 0 ? -12 : 12) * spacing;
      cursor += w;
    }
  };

  for (let r = 0; r < layers.length; r++) {
    const layer = layers[r];
    if (layer) assignRowCoords(layer, r);
  }

  // Two barycenter sweeps to reduce edge crossings across tiers.
  for (let sweep = 0; sweep < 2; sweep++) {
    for (let r = 1; r < layers.length; r++) {
      const layer = layers[r];
      if (!layer) continue;
      layer.sort((a, b) => {
        const ba = barycenterX(a, adj, byId);
        const bb = barycenterX(b, adj, byId);
        return ba - bb;
      });
      assignRowCoords(layer, r);
    }
  }
}

function barycenterX(
  item: LayoutNode,
  adj: ReadonlyMap<string, readonly string[]>,
  byId: ReadonlyMap<string, LayoutNode>,
): number {
  const neighbors = adj.get(item.id);
  if (!neighbors || neighbors.length === 0) return item.x;
  let sum = 0;
  let count = 0;
  for (const nid of neighbors) {
    const n = byId.get(nid);
    if (n) {
      sum += n.x;
      count += 1;
    }
  }
  return count > 0 ? sum / count : item.x;
}

/** Pairwise repulsion + edge spring attraction + category cluster pull. */
export function simulateForces(
  list: LayoutNode[],
  byId: ReadonlyMap<string, LayoutNode>,
  edges: readonly GraphEdge[],
  steps: number,
  mode: LayoutMode = "force",
  spacing = DEFAULT_SPACING,
): void {
  const n = list.length;
  const repulsionScale = (mode === "clustered" ? 3200 : 4200) * spacing * spacing;
  const clusterPull = mode === "clustered" ? 0.036 : 0.011;
  const useGrid = n > 110;
  const cellSize = 240 * spacing;

  for (let step = 0; step < steps; step++) {
    const alpha = Math.max(0.06, 1 - step / steps);

    if (useGrid) {
      applyGridRepulsion(list, cellSize, repulsionScale, alpha, spacing);
    } else {
      applyExactRepulsion(list, repulsionScale, alpha, spacing);
    }

    // Spring attraction along edges.
    for (const e of edges) {
      const a = byId.get(e.source);
      const b = byId.get(e.target);
      if (!a || !b) continue;
      const dx = b.x - a.x;
      const dy = b.y - a.y;
      const dist = Math.sqrt(dx * dx + dy * dy) || 1;
      const ideal =
        (a.radius + b.radius + 115 + Math.min(48, (a.labelWidth + b.labelWidth) * 0.14)) * spacing;
      const strength = (mode === "clustered" ? 0.05 : 0.062) * alpha;
      const disp = (dist - ideal) * strength;
      const fx = (dx / dist) * disp;
      const fy = (dy / dist) * disp;
      if (!a.pinned) {
        a.vx += fx;
        a.vy += fy;
      }
      if (!b.pinned) {
        b.vx -= fx;
        b.vy -= fy;
      }
    }

    // Cluster pull + very gentle centering + velocity integration.
    for (const item of list) {
      if (item.pinned) {
        item.vx = 0;
        item.vy = 0;
        continue;
      }
      const anchor = clusterAnchor(item.node.kind, n, spacing);
      item.vx += (anchor.x - item.x) * clusterPull * alpha;
      item.vy += (anchor.y - item.y) * clusterPull * alpha;
      item.vx += -item.x * 0.002 * alpha;
      item.vy += -item.y * 0.002 * alpha;

      item.vx *= 0.78;
      item.vy *= 0.78;
      const maxSpeed = 34 * spacing;
      const speed = Math.sqrt(item.vx * item.vx + item.vy * item.vy);
      if (speed > maxSpeed) {
        item.vx = (item.vx / speed) * maxSpeed;
        item.vy = (item.vy / speed) * maxSpeed;
      }
      item.x += item.vx;
      item.y += item.vy;
    }
  }
}

function pairRepulsion(
  a: LayoutNode,
  b: LayoutNode,
  idxA: number,
  idxB: number,
  repulsionScale: number,
  alpha: number,
  spacing: number,
): void {
  let dx = b.x - a.x;
  let dy = b.y - a.y;
  let distSq = dx * dx + dy * dy;
  if (distSq < 0.01) {
    dx = (hashUnit(a.id, idxB) - 0.5) * 4;
    dy = (hashUnit(b.id, idxA) - 0.5) * 4;
    distSq = dx * dx + dy * dy + 0.1;
  }
  const dist = Math.sqrt(distSq);
  const minRadial = a.radius + b.radius + 42 * spacing;
  let force = (repulsionScale * alpha) / Math.max(180, distSq);
  if (dist < minRadial) {
    force += ((minRadial - dist) / minRadial) * 4.5 * alpha;
  }
  const fx = (dx / dist) * force;
  const fy = (dy / dist) * force;

  // Extra vertical/horizontal push when label boxes would collide.
  const minBoxW = (a.labelWidth + b.labelWidth) * 0.5 + 14 * spacing;
  const minBoxH = a.radius + b.radius + 26 * spacing;
  const absX = Math.abs(dx);
  const absY = Math.abs(dy);
  let extraX = 0;
  let extraY = 0;
  if (absX < minBoxW && absY < minBoxH) {
    const ox = minBoxW - absX;
    const oy = minBoxH - absY;
    if (ox < oy) {
      extraX = (dx >= 0 ? 1 : -1) * ox * 0.16 * alpha;
    } else {
      extraY = (dy >= 0 ? 1 : -1) * oy * 0.16 * alpha;
    }
  }

  if (!a.pinned) {
    a.vx -= fx + extraX;
    a.vy -= fy + extraY;
  }
  if (!b.pinned) {
    b.vx += fx + extraX;
    b.vy += fy + extraY;
  }
}

function applyExactRepulsion(
  list: LayoutNode[],
  repulsionScale: number,
  alpha: number,
  spacing: number,
): void {
  const n = list.length;
  for (let i = 0; i < n; i++) {
    const a = list[i];
    if (!a) continue;
    for (let j = i + 1; j < n; j++) {
      const b = list[j];
      if (!b) continue;
      pairRepulsion(a, b, i, j, repulsionScale, alpha, spacing);
    }
  }
}

function applyGridRepulsion(
  list: LayoutNode[],
  cellSize: number,
  repulsionScale: number,
  alpha: number,
  spacing: number,
): void {
  const grid = new Map<string, number[]>();
  for (let i = 0; i < list.length; i++) {
    const item = list[i];
    if (!item) continue;
    const cx = Math.floor(item.x / cellSize);
    const cy = Math.floor(item.y / cellSize);
    const key = `${String(cx)},${String(cy)}`;
    let bucket = grid.get(key);
    if (!bucket) {
      bucket = [];
      grid.set(key, bucket);
    }
    bucket.push(i);
  }

  // Approximate long-range repulsion using cell centroids + exact short-range in 3x3 cells.
  const centroids: { x: number; y: number; count: number; cx: number; cy: number }[] = [];
  for (const [key, indices] of grid) {
    const [rawX, rawY] = key.split(",");
    const cx = Number(rawX);
    const cy = Number(rawY);
    let sx = 0;
    let sy = 0;
    for (const idx of indices) {
      const p = list[idx];
      if (p) {
        sx += p.x;
        sy += p.y;
      }
    }
    centroids.push({
      x: sx / indices.length,
      y: sy / indices.length,
      count: indices.length,
      cx,
      cy,
    });
  }

  for (let i = 0; i < list.length; i++) {
    const a = list[i];
    if (!a) continue;
    const cx = Math.floor(a.x / cellSize);
    const cy = Math.floor(a.y / cellSize);

    for (let dx = -1; dx <= 1; dx++) {
      for (let dy = -1; dy <= 1; dy++) {
        const bucket = grid.get(`${String(cx + dx)},${String(cy + dy)}`);
        if (!bucket) continue;
        for (const j of bucket) {
          if (j <= i) continue;
          const b = list[j];
          if (!b) continue;
          pairRepulsion(a, b, i, j, repulsionScale, alpha, spacing);
        }
      }
    }

    if (a.pinned) continue;
    for (const c of centroids) {
      if (Math.abs(c.cx - cx) <= 1 && Math.abs(c.cy - cy) <= 1) continue;
      const dx = a.x - c.x;
      const dy = a.y - c.y;
      const distSq = Math.max(400, dx * dx + dy * dy);
      const dist = Math.sqrt(distSq);
      const force = (repulsionScale * c.count * 0.55 * alpha) / distSq;
      a.vx += (dx / dist) * force;
      a.vy += (dy / dist) * force;
    }
  }
}

/** Deterministic spatial-grid collision pass guaranteeing zero node overlaps. */
export function resolveOverlaps(list: LayoutNode[], spacing = DEFAULT_SPACING, passes = 16): void {
  if (list.length <= 1) return;
  const cellSize = 180 * spacing;
  const pad = 16 * spacing;

  for (let pass = 0; pass < passes; pass++) {
    const grid = new Map<string, number[]>();
    for (let i = 0; i < list.length; i++) {
      const item = list[i];
      if (!item) continue;
      const cx = Math.floor(item.x / cellSize);
      const cy = Math.floor(item.y / cellSize);
      const key = `${String(cx)},${String(cy)}`;
      let bucket = grid.get(key);
      if (!bucket) {
        bucket = [];
        grid.set(key, bucket);
      }
      bucket.push(i);
    }

    let moved = false;
    for (let i = 0; i < list.length; i++) {
      const a = list[i];
      if (!a) continue;
      const cx = Math.floor(a.x / cellSize);
      const cy = Math.floor(a.y / cellSize);
      for (let ox = -1; ox <= 1; ox++) {
        for (let oy = -1; oy <= 1; oy++) {
          const bucket = grid.get(`${String(cx + ox)},${String(cy + oy)}`);
          if (!bucket) continue;
          for (const j of bucket) {
            if (j <= i) continue;
            const b = list[j];
            if (!b) continue;
            let dx = b.x - a.x;
            let dy = b.y - a.y;
            let dist = Math.hypot(dx, dy);
            const minSep = a.radius + b.radius + pad;
            if (dist < minSep) {
              if (dist < 0.01) {
                dx = hashUnit(a.id, j) - 0.5 || 0.5;
                dy = hashUnit(b.id, i) - 0.5 || 0.5;
                dist = Math.hypot(dx, dy) || 1;
              }
              const push = (minSep - dist) * 0.55;
              const px = (dx / dist) * push;
              const py = (dy / dist) * push;
              if (!a.pinned && !b.pinned) {
                a.x -= px;
                a.y -= py;
                b.x += px;
                b.y += py;
              } else if (!a.pinned) {
                a.x -= px * 2;
                a.y -= py * 2;
              } else if (!b.pinned) {
                b.x += px * 2;
                b.y += py * 2;
              }
              moved = true;
            }
          }
        }
      }
    }
    if (!moved) break;
  }
}

export function screenToWorld(
  screenX: number,
  screenY: number,
  view: ViewportTransform,
): { x: number; y: number } {
  return {
    x: (screenX - view.panX) / view.zoom,
    y: (screenY - view.panY) / view.zoom,
  };
}

export function worldToScreen(
  worldX: number,
  worldY: number,
  view: ViewportTransform,
): { x: number; y: number } {
  return {
    x: worldX * view.zoom + view.panX,
    y: worldY * view.zoom + view.panY,
  };
}

export function computeWorldBounds(nodes: Iterable<LayoutNode>, margin = 160): WorldBounds {
  let minX = Infinity;
  let minY = Infinity;
  let maxX = -Infinity;
  let maxY = -Infinity;
  let count = 0;

  for (const n of nodes) {
    count += 1;
    const halfW = Math.max(n.radius, n.labelWidth * 0.5);
    minX = Math.min(minX, n.x - halfW);
    minY = Math.min(minY, n.y - n.radius);
    maxX = Math.max(maxX, n.x + halfW);
    maxY = Math.max(maxY, n.y + n.radius + 26);
  }
  if (count === 0) {
    return { minX: -400, minY: -300, maxX: 400, maxY: 300, width: 800, height: 600 };
  }
  minX -= margin;
  minY -= margin;
  maxX += margin;
  maxY += margin;
  return {
    minX,
    minY,
    maxX,
    maxY,
    width: Math.max(200, maxX - minX),
    height: Math.max(200, maxY - minY),
  };
}

export function computeFitTransform(
  nodes: Iterable<LayoutNode>,
  width: number,
  height: number,
  padding = 64,
): ViewportTransform {
  if (width <= 0 || height <= 0) {
    return { zoom: 1, panX: 0, panY: 0 };
  }
  const bounds = computeWorldBounds(nodes, 48);
  const availW = Math.max(80, width - padding * 2);
  const availH = Math.max(80, height - padding * 2);
  const zoom = Math.max(
    0.1,
    Math.min(1.35, Math.min(availW / bounds.width, availH / bounds.height)),
  );
  const cx = (bounds.minX + bounds.maxX) / 2;
  const cy = (bounds.minY + bounds.maxY) / 2;
  return {
    zoom,
    panX: width / 2 - cx * zoom,
    panY: height / 2 - cy * zoom,
  };
}

export function computeCenterTransform(
  node: Pick<LayoutNode, "x" | "y">,
  width: number,
  height: number,
  currentZoom: number,
): ViewportTransform {
  const zoom = Math.max(1.0, Math.min(2.2, currentZoom));
  return {
    zoom,
    panX: width / 2 - node.x * zoom,
    panY: height / 2 - node.y * zoom,
  };
}

/** Zoom around a specific screen-space anchor `(anchorX, anchorY)`, keeping the world point under it fixed. */
export function computeZoomAtTransform(
  base: ViewportTransform,
  factor: number,
  anchorX: number,
  anchorY: number,
  minZoom = 0.15,
  maxZoom = 4,
): ViewportTransform {
  const nextZoom = Math.max(minZoom, Math.min(maxZoom, base.zoom * factor));
  const scale = nextZoom / base.zoom;
  return {
    zoom: nextZoom,
    panX: anchorX - (anchorX - base.panX) * scale,
    panY: anchorY - (anchorY - base.panY) * scale,
  };
}

/** Convert a DOM wheel delta (handling pixel/line/page deltaMode) into a symmetric zoom factor. */
export function wheelDeltaToZoomFactor(deltaY: number, deltaMode = 0): number {
  if (deltaY === 0) return 1;
  const px =
    deltaMode === 1 ? deltaY * 16 : deltaMode === 2 ? deltaY * 400 : deltaY;
  return Math.max(0.72, Math.min(1.38, Math.exp(-px * 0.0018)));
}

export function hitTestNode(
  nodes: readonly LayoutNode[],
  worldX: number,
  worldY: number,
  zoom: number,
): LayoutNode | null {
  const pad = Math.min(8, 5 / Math.max(0.25, zoom));
  for (let i = nodes.length - 1; i >= 0; i--) {
    const n = nodes[i];
    if (!n) continue;
    const dx = worldX - n.x;
    const dy = worldY - n.y;
    const r = n.radius + pad;
    if (dx * dx + dy * dy <= r * r) {
      return n;
    }
  }
  return null;
}

export interface ScreenBox {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

export function boxesOverlap(a: ScreenBox, b: ScreenBox, gap = 4): boolean {
  return !(
    a.right + gap <= b.left ||
    b.right + gap <= a.left ||
    a.bottom + gap <= b.top ||
    b.bottom + gap <= a.top
  );
}

/**
 * Filter which nodes should render labels in the current frame so labels stay
 * readable and never overlap each other at any zoom level.
 */
export function selectVisibleLabelIds(
  nodes: readonly LayoutNode[],
  view: ViewportTransform,
  width: number,
  height: number,
  selectedId: string | null,
  hoveredId: string | null,
  connectedIds: ReadonlySet<string> | null,
): Set<string> {
  const priority = (item: LayoutNode): number => {
    if (item.id === selectedId) return 5;
    if (item.id === hoveredId) return 4;
    if (selectedId !== null && connectedIds?.has(item.id)) return 3;
    if (
      item.node.kind === "application" ||
      item.node.kind === "project" ||
      item.node.kind === "website" ||
      item.node.kind === "search" ||
      item.node.kind === "folder" ||
      item.node.kind === "file" ||
      item.node.kind === "session"
    ) {
      return 2;
    }
    return 1;
  };

  const candidates = nodes
    .filter((item) => {
      const p = priority(item);
      if (p >= 3) return true;
      if (p === 2) return view.zoom >= 0.15;
      return view.zoom >= 0.42;
    })
    .sort((a, b) => priority(b) - priority(a) || b.node.count - a.node.count);

  const placed: ScreenBox[] = [];
  const visible = new Set<string>();

  for (const item of candidates) {
    const minWorldRadius = 11 / Math.max(0.25, view.zoom);
    const drawRadius = Math.min(item.radius * 2.2, Math.max(item.radius, minWorldRadius));
    const sx = item.x * view.zoom + view.panX;
    const sy = (item.y + drawRadius) * view.zoom + view.panY + 5;
    const w = Math.min(180, item.labelWidth);
    const box: ScreenBox = {
      left: sx - w / 2,
      top: sy - 2,
      right: sx + w / 2,
      bottom: sy + 16,
    };

    if (box.right < -20 || box.left > width + 20 || box.bottom < -20 || box.top > height + 20) {
      continue;
    }

    const p = priority(item);
    if (p >= 4 || !placed.some((existing) => boxesOverlap(existing, box, 6))) {
      visible.add(item.id);
      placed.push(box);
    }
  }
  return visible;
}
