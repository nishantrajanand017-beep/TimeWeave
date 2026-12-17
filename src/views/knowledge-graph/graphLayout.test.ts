import { describe, expect, it } from "vitest";
import type { GraphEdge, GraphNode, GraphNodeKind } from "../../contracts/records";
import {
  boxesOverlap,
  buildLayout,
  computeCenterTransform,
  computeFitTransform,
  computeWorldBounds,
  computeZoomAtTransform,
  hitTestNode,
  type LayoutNode,
  screenToWorld,
  selectVisibleLabelIds,
  wheelDeltaToZoomFactor,
  worldToScreen,
} from "./graphLayout";

const KINDS: readonly GraphNodeKind[] = [
  "application",
  "project",
  "website",
  "page",
  "search",
  "folder",
  "file",
  "session",
  "activity",
];

function makeSyntheticGraph(nodeCount: number): { nodes: GraphNode[]; edges: GraphEdge[] } {
  const nodes: GraphNode[] = [];
  const edges: GraphEdge[] = [];
  for (let i = 0; i < nodeCount; i++) {
    const kind = KINDS[i % KINDS.length] ?? "activity";
    const id = `${kind}:${String(i)}`;
    nodes.push({
      id,
      kind,
      label: `Fixture ${kind} ${String(i)}`,
      subtitle: `sub-${String(i)}`,
      app_id: kind === "application" ? `app${String(i)}.exe` : null,
      timestamp: 1_700_000_000_000 + i * 1_000,
      activity_id: kind === "activity" ? i + 1 : null,
      session_id: kind === "session" ? i + 1 : null,
      project_id: kind === "project" ? i + 1 : null,
      count: (i % 7) + 1,
      active_ms: 60_000,
      expandable: true,
      metadata: [],
    });
    if (i > 0) {
      const targetIdx = Math.floor((i - 1) / 3);
      edges.push({
        id: `e:${String(i)}`,
        source: `${KINDS[targetIdx % KINDS.length] ?? "activity"}:${String(targetIdx)}`,
        target: id,
        kind: "recorded_activity",
        label: "linked",
        weight: 1,
      });
    }
  }
  return { nodes, edges };
}

function countOverlappingNodePairs(layout: ReadonlyMap<string, LayoutNode>): number {
  const list = [...layout.values()];
  let overlaps = 0;
  for (let i = 0; i < list.length; i++) {
    const a = list[i];
    if (!a) continue;
    for (let j = i + 1; j < list.length; j++) {
      const b = list[j];
      if (!b) continue;
      const dist = Math.hypot(b.x - a.x, b.y - a.y);
      if (dist < a.radius + b.radius + 4) {
        overlaps += 1;
      }
    }
  }
  return overlaps;
}

describe("Knowledge Graph layout & navigation math", () => {
  it.each([35, 100, 500])("produces spacious non-overlapping layout for %i nodes", (count) => {
    const { nodes, edges } = makeSyntheticGraph(count);
    const t0 = performance.now();
    const layout = buildLayout(nodes, edges, undefined, { mode: "force", spacing: 1.25 });
    const elapsedMs = performance.now() - t0;

    expect(layout.size).toBe(count);
    expect(countOverlappingNodePairs(layout)).toBe(0);

    const bounds = computeWorldBounds(layout.values(), 0);
    expect(bounds.width).toBeGreaterThan(450);
    expect(bounds.height).toBeGreaterThan(350);
    // Keep layout fast enough for interactive 500-node graphs.
    expect(elapsedMs).toBeLessThan(2_000);
  });

  it("expands spacing when spacing multiplier increases", () => {
    const { nodes, edges } = makeSyntheticGraph(35);
    const compact = buildLayout(nodes, edges, undefined, { mode: "force", spacing: 0.8 });
    const spacious = buildLayout(nodes, edges, undefined, { mode: "force", spacing: 2.0 });

    const b1 = computeWorldBounds(compact.values(), 0);
    const b2 = computeWorldBounds(spacious.values(), 0);
    expect(b2.width).toBeGreaterThan(b1.width);
    expect(b2.height).toBeGreaterThan(b1.height);
  });

  it("supports clustered and layered modes cleanly", () => {
    const { nodes, edges } = makeSyntheticGraph(50);
    const clustered = buildLayout(nodes, edges, undefined, { mode: "clustered", spacing: 1.2 });
    const layered = buildLayout(nodes, edges, undefined, { mode: "layered", spacing: 1.2 });
    expect(countOverlappingNodePairs(clustered)).toBe(0);
    expect(countOverlappingNodePairs(layered)).toBe(0);
  });

  it("avoids overlapping screen labels at fit zoom", () => {
    const { nodes, edges } = makeSyntheticGraph(100);
    const layout = buildLayout(nodes, edges, undefined, { mode: "force", spacing: 1.25 });
    const list = [...layout.values()];
    const view = computeFitTransform(list, 1000, 700);
    const visible = selectVisibleLabelIds(list, view, 1000, 700, null, null, null);

    expect(visible.size).toBeGreaterThan(0);

    const boxes = list
      .filter((n) => visible.has(n.id))
      .map((n) => {
        const minWorldRadius = 11 / Math.max(0.25, view.zoom);
        const drawR = Math.min(n.radius * 2.2, Math.max(n.radius, minWorldRadius));
        const sx = n.x * view.zoom + view.panX;
        const sy = (n.y + drawR) * view.zoom + view.panY + 5;
        const w = Math.min(180, n.labelWidth);
        return { left: sx - w / 2, top: sy - 2, right: sx + w / 2, bottom: sy + 16 };
      });

    for (let i = 0; i < boxes.length; i++) {
      for (let j = i + 1; j < boxes.length; j++) {
        const a = boxes[i];
        const b = boxes[j];
        if (a && b) {
          expect(boxesOverlap(a, b, 2)).toBe(false);
        }
      }
    }
  });

  it("centers a selected node and round-trips screen/world coordinates", () => {
    const { nodes, edges } = makeSyntheticGraph(35);
    const layout = buildLayout(nodes, edges);
    const target = [...layout.values()][5];
    expect(target).toBeDefined();
    if (!target) return;

    const centered = computeCenterTransform(target, 1200, 800, 0.4);
    expect(centered.zoom).toBeGreaterThanOrEqual(1.0);
    const screen = worldToScreen(target.x, target.y, centered);
    expect(screen.x).toBeCloseTo(600, 5);
    expect(screen.y).toBeCloseTo(400, 5);

    const back = screenToWorld(screen.x, screen.y, centered);
    expect(back.x).toBeCloseTo(target.x, 5);
    expect(back.y).toBeCloseTo(target.y, 5);

    const hit = hitTestNode([...layout.values()], target.x, target.y, centered.zoom);
    expect(hit?.id).toBe(target.id);
  });

  it("maps wheel deltas symmetrically and handles pixel, line, and page modes", () => {
    const up = wheelDeltaToZoomFactor(-120, 0);
    const down = wheelDeltaToZoomFactor(120, 0);
    expect(up).toBeGreaterThan(1);
    expect(down).toBeLessThan(1);
    expect(up * down).toBeCloseTo(1, 5);
    expect(wheelDeltaToZoomFactor(0, 0)).toBe(1);

    const lineUp = wheelDeltaToZoomFactor(-3, 1);
    const pageDown = wheelDeltaToZoomFactor(1, 2);
    expect(lineUp).toBeGreaterThan(1);
    expect(pageDown).toBeLessThan(1);
    expect(wheelDeltaToZoomFactor(-5000, 0)).toBe(1.38);
    expect(wheelDeltaToZoomFactor(5000, 0)).toBe(0.72);
  });

  it("zooms around the cursor position while keeping its world point fixed", () => {
    const base = { zoom: 1, panX: 120, panY: 80 };
    const cursorX = 240;
    const cursorY = 175;
    const centerX = 500;
    const centerY = 325;

    const worldBefore = screenToWorld(cursorX, cursorY, base);
    const zoomedIn = computeZoomAtTransform(base, wheelDeltaToZoomFactor(-120), cursorX, cursorY);
    expect(zoomedIn.zoom).toBeGreaterThan(base.zoom);
    const worldAfterIn = screenToWorld(cursorX, cursorY, zoomedIn);
    expect(worldAfterIn.x).toBeCloseTo(worldBefore.x, 5);
    expect(worldAfterIn.y).toBeCloseTo(worldBefore.y, 5);

    const centeredZoom = computeZoomAtTransform(base, wheelDeltaToZoomFactor(-120), centerX, centerY);
    expect(zoomedIn.panX).not.toBeCloseTo(centeredZoom.panX, 3);
    expect(zoomedIn.panY).not.toBeCloseTo(centeredZoom.panY, 3);

    const zoomedOut = computeZoomAtTransform(
      zoomedIn,
      wheelDeltaToZoomFactor(120),
      cursorX,
      cursorY,
    );
    expect(zoomedOut.zoom).toBeCloseTo(base.zoom, 5);
    const worldAfterOut = screenToWorld(cursorX, cursorY, zoomedOut);
    expect(worldAfterOut.x).toBeCloseTo(worldBefore.x, 5);
    expect(worldAfterOut.y).toBeCloseTo(worldBefore.y, 5);
  });
});
