import {
  type KeyboardEvent as ReactKeyboardEvent,
  type MouseEvent as ReactMouseEvent,
  useCallback,
  useEffect,
  useImperativeHandle,
  useRef,
  useState,
} from "react";
import type { GraphEdge, GraphNode } from "../../contracts/records";
import { drawNodeIcon } from "./graphIcons";
import {
  buildLayout,
  computeCenterTransform,
  computeFitTransform,
  computeWorldBounds,
  computeZoomAtTransform,
  hitTestNode,
  type LayoutMode,
  type LayoutNode,
  screenToWorld,
  selectVisibleLabelIds,
  type ViewportTransform,
  wheelDeltaToZoomFactor,
} from "./graphLayout";
import { getConnectedIds, KIND_STYLES } from "./graphModel";

export interface GraphCanvasHandle {
  zoomIn: () => void;
  zoomOut: () => void;
  fitToScreen: () => void;
  centerNode: (nodeId?: string | null) => void;
  resetLayout: () => void;
}

interface GraphCanvasProps {
  nodes: readonly GraphNode[];
  edges: readonly GraphEdge[];
  selectedId: string | null;
  layoutMode: LayoutMode;
  spacing: number;
  layoutNonce: number;
  onSelect: (id: string | null) => void;
  onExpand: (id: string) => void;
  canvasRef?: React.Ref<GraphCanvasHandle>;
}

interface ScrollbarState {
  hThumbLeftPct: number;
  hThumbWidthPct: number;
  vThumbTopPct: number;
  vThumbHeightPct: number;
  totalWidth: number;
  totalHeight: number;
  minX: number;
  minY: number;
}

function truncateLabel(text: string, max = 22): string {
  if (text.length <= max) return text;
  return `${text.slice(0, max - 1)}…`;
}

function drawRoundedRectPath(
  ctx: CanvasRenderingContext2D,
  x: number,
  y: number,
  w: number,
  h: number,
  r: number,
): void {
  const rad = Math.min(r, w / 2, h / 2);
  ctx.beginPath();
  ctx.moveTo(x + rad, y);
  ctx.lineTo(x + w - rad, y);
  ctx.quadraticCurveTo(x + w, y, x + w, y + rad);
  ctx.lineTo(x + w, y + h - rad);
  ctx.quadraticCurveTo(x + w, y + h, x + w - rad, y + h);
  ctx.lineTo(x + rad, y + h);
  ctx.quadraticCurveTo(x, y + h, x, y + h - rad);
  ctx.lineTo(x, y + rad);
  ctx.quadraticCurveTo(x, y, x + rad, y);
  ctx.closePath();
}

function drawHexagonPath(ctx: CanvasRenderingContext2D, cx: number, cy: number, r: number): void {
  ctx.beginPath();
  for (let i = 0; i < 6; i++) {
    const angle = (Math.PI / 3) * i - Math.PI / 6;
    const px = cx + Math.cos(angle) * r;
    const py = cy + Math.sin(angle) * r;
    if (i === 0) ctx.moveTo(px, py);
    else ctx.lineTo(px, py);
  }
  ctx.closePath();
}

function computeScrollbars(
  nodes: Iterable<LayoutNode>,
  view: ViewportTransform,
  width: number,
  height: number,
): ScrollbarState {
  const bounds = computeWorldBounds(nodes, 220);
  const visMinX = -view.panX / view.zoom;
  const visMaxX = (width - view.panX) / view.zoom;
  const visMinY = -view.panY / view.zoom;
  const visMaxY = (height - view.panY) / view.zoom;

  const minX = Math.min(bounds.minX, visMinX);
  const maxX = Math.max(bounds.maxX, visMaxX);
  const minY = Math.min(bounds.minY, visMinY);
  const maxY = Math.max(bounds.maxY, visMaxY);

  const totalWidth = Math.max(1, maxX - minX);
  const totalHeight = Math.max(1, maxY - minY);

  const hThumbWidthPct = Math.max(8, Math.min(100, ((visMaxX - visMinX) / totalWidth) * 100));
  const hThumbLeftPct = Math.max(
    0,
    Math.min(100 - hThumbWidthPct, ((visMinX - minX) / totalWidth) * 100),
  );
  const vThumbHeightPct = Math.max(8, Math.min(100, ((visMaxY - visMinY) / totalHeight) * 100));
  const vThumbTopPct = Math.max(
    0,
    Math.min(100 - vThumbHeightPct, ((visMinY - minY) / totalHeight) * 100),
  );

  return {
    hThumbLeftPct,
    hThumbWidthPct,
    vThumbTopPct,
    vThumbHeightPct,
    totalWidth,
    totalHeight,
    minX,
    minY,
  };
}

export function GraphCanvas({
  nodes,
  edges,
  selectedId,
  layoutMode,
  spacing,
  layoutNonce,
  onSelect,
  onExpand,
  canvasRef,
}: GraphCanvasProps) {
  const wrapRef = useRef<HTMLDivElement>(null);
  const elRef = useRef<HTMLCanvasElement>(null);
  const layoutMapRef = useRef<Map<string, LayoutNode>>(new Map());
  const viewRef = useRef<ViewportTransform>({ zoom: 1, panX: 0, panY: 0 });
  const targetViewRef = useRef<ViewportTransform>({ zoom: 1, panX: 0, panY: 0 });
  const sizeRef = useRef<{ width: number; height: number }>({ width: 900, height: 600 });
  const viewAnimRef = useRef<number | null>(null);
  const nodeAnimRef = useRef<number | null>(null);
  const dragRef = useRef<{
    kind: "pan" | "node";
    nodeId?: string;
    startX: number;
    startY: number;
    lastX: number;
    lastY: number;
    moved: boolean;
  } | null>(null);
  const hoveredIdRef = useRef<string | null>(null);
  const [tooltip, setTooltip] = useState<{ x: number; y: number; node: GraphNode } | null>(null);
  const [zoomPct, setZoomPct] = useState(100);
  const [scrollbars, setScrollbars] = useState<ScrollbarState>({
    hThumbLeftPct: 0,
    hThumbWidthPct: 100,
    vThumbTopPct: 0,
    vThumbHeightPct: 100,
    totalWidth: 800,
    totalHeight: 600,
    minX: -400,
    minY: -300,
  });

  const syncHud = useCallback(() => {
    const { width, height } = sizeRef.current;
    setZoomPct(Math.round(viewRef.current.zoom * 100));
    setScrollbars(computeScrollbars(layoutMapRef.current.values(), viewRef.current, width, height));
  }, []);

  const draw = useCallback(() => {
    const canvas = elRef.current;
    if (!canvas) return;
    const ctx = canvas.getContext("2d");
    if (!ctx) return;

    const { width, height } = sizeRef.current;
    const dpr = typeof window !== "undefined" ? window.devicePixelRatio || 1 : 1;
    const targetW = Math.max(1, Math.floor(width * dpr));
    const targetH = Math.max(1, Math.floor(height * dpr));
    if (canvas.width !== targetW || canvas.height !== targetH) {
      canvas.width = targetW;
      canvas.height = targetH;
    }

    ctx.save();
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);

    // Dark navy workspace background.
    ctx.fillStyle = "#0b1220";
    ctx.fillRect(0, 0, width, height);

    const view = viewRef.current;
    const hoveredId = hoveredIdRef.current;
    const focusId = selectedId ?? hoveredId;
    const connected = focusId ? getConnectedIds(focusId, edges) : null;

    // Subtle navy dot grid in world space.
    const gridStep = 56 * view.zoom;
    if (gridStep >= 14) {
      ctx.fillStyle = "rgba(148, 163, 184, 0.12)";
      const ox = ((view.panX % gridStep) + gridStep) % gridStep;
      const oy = ((view.panY % gridStep) + gridStep) % gridStep;
      for (let gx = ox; gx < width; gx += gridStep) {
        for (let gy = oy; gy < height; gy += gridStep) {
          ctx.fillRect(gx, gy, 1, 1);
        }
      }
    }

    ctx.translate(view.panX, view.panY);
    ctx.scale(view.zoom, view.zoom);

    const layoutMap = layoutMapRef.current;
    const worldVisMinX = -view.panX / view.zoom - 180;
    const worldVisMaxX = (width - view.panX) / view.zoom + 180;
    const worldVisMinY = -view.panY / view.zoom - 180;
    const worldVisMaxY = (height - view.panY) / view.zoom + 180;

    // 1. Thin cyan/teal connecting lines (culled when both ends are far off-screen).
    for (const e of edges) {
      const a = layoutMap.get(e.source);
      const b = layoutMap.get(e.target);
      if (!a || !b) continue;
      if (
        (a.x < worldVisMinX && b.x < worldVisMinX) ||
        (a.x > worldVisMaxX && b.x > worldVisMaxX) ||
        (a.y < worldVisMinY && b.y < worldVisMinY) ||
        (a.y > worldVisMaxY && b.y > worldVisMaxY)
      ) {
        continue;
      }

      const isActive = focusId !== null && (e.source === focusId || e.target === focusId);
      const isDimmed = focusId !== null && !isActive;

      ctx.beginPath();
      ctx.moveTo(a.x, a.y);
      ctx.lineTo(b.x, b.y);
      if (isActive) {
        ctx.strokeStyle = "rgba(34, 211, 238, 0.88)";
        ctx.lineWidth = Math.min(2.4, (1.15 + Math.log2(1 + e.weight) * 0.25) / view.zoom);
      } else if (isDimmed) {
        ctx.strokeStyle = "rgba(34, 211, 238, 0.06)";
        ctx.lineWidth = 0.8 / view.zoom;
      } else {
        ctx.strokeStyle = "rgba(45, 212, 191, 0.3)";
        ctx.lineWidth = Math.min(1.8, (0.9 + Math.log2(1 + e.weight) * 0.15) / view.zoom);
      }
      ctx.stroke();

      if (isActive && view.zoom >= 0.5) {
        const mx = (a.x + b.x) / 2;
        const my = (a.y + b.y) / 2;
        ctx.font = `${String(10 / Math.max(0.75, Math.min(1.2, view.zoom)))}px "Segoe UI", system-ui, sans-serif`;
        ctx.fillStyle = "rgba(165, 243, 252, 0.92)";
        ctx.textAlign = "center";
        ctx.textBaseline = "middle";
        ctx.fillText(e.label, mx, my - 5 / view.zoom);
      }
    }

    // 2. Determine collision-free visible labels at current zoom.
    const allLayoutNodes = [...layoutMap.values()];
    const visibleLabels = selectVisibleLabelIds(
      allLayoutNodes,
      view,
      width,
      height,
      selectedId,
      hoveredId,
      connected,
    );

    // 3. Draw nodes (dimmed first, active/selected last).
    const ordered = allLayoutNodes.sort((a, b) => {
      const aScore =
        a.id === selectedId ? 3 : connected?.has(a.id) ? 2 : a.id === hoveredId ? 1 : 0;
      const bScore =
        b.id === selectedId ? 3 : connected?.has(b.id) ? 2 : b.id === hoveredId ? 1 : 0;
      return aScore - bScore;
    });

    for (const item of ordered) {
      const { node, x, y, radius } = item;
      if (
        x + radius < worldVisMinX ||
        x - radius > worldVisMaxX ||
        y + radius < worldVisMinY ||
        y - radius > worldVisMaxY
      ) {
        continue;
      }

      const style = KIND_STYLES[node.kind];
      const isSelected = node.id === selectedId;
      const isHovered = node.id === hoveredId;
      const isNeighbor = connected ? connected.has(node.id) : true;
      const alpha = isNeighbor ? 1 : 0.16;
      const minWorldRadius = 11 / Math.max(0.25, view.zoom);
      const drawRadius = Math.min(radius * 2.2, Math.max(radius, minWorldRadius));

      ctx.save();
      ctx.globalAlpha = alpha;

      if (node.kind === "project") {
        drawHexagonPath(ctx, x, y, drawRadius + 1);
      } else if (node.kind === "folder" || node.kind === "file") {
        drawRoundedRectPath(ctx, x - drawRadius, y - drawRadius, drawRadius * 2, drawRadius * 2, 5);
      } else {
        ctx.beginPath();
        ctx.arc(x, y, drawRadius, 0, Math.PI * 2);
      }

      ctx.fillStyle = style.color;
      ctx.fill();

      ctx.lineWidth =
        (isSelected || isHovered ? 2.2 : 1.3) / Math.max(0.45, Math.min(1.2, view.zoom));
      ctx.strokeStyle = isSelected ? "#ffffff" : style.border;
      ctx.stroke();

      if (isSelected) {
        ctx.beginPath();
        ctx.arc(x, y, drawRadius + 5 / Math.max(0.5, view.zoom), 0, Math.PI * 2);
        ctx.strokeStyle = "rgba(34, 211, 238, 0.85)";
        ctx.lineWidth = 1.5 / Math.max(0.5, view.zoom);
        ctx.stroke();
      }

      drawNodeIcon(ctx, node, x, y, drawRadius);

      if (visibleLabels.has(node.id)) {
        const text = truncateLabel(node.label, isSelected || isHovered ? 34 : 24);
        const fontSize =
          (isSelected || isHovered ? 12.5 : 11.5) / Math.max(0.32, Math.min(1.35, view.zoom));
        ctx.font = `${isSelected ? "600 " : "500 "}${String(fontSize)}px "Segoe UI", system-ui, sans-serif`;
        ctx.textAlign = "center";
        ctx.textBaseline = "top";
        const labelY = y + drawRadius + 5 / Math.max(0.45, view.zoom);
        const textW = ctx.measureText(text).width + 10 / Math.max(0.45, view.zoom);
        const pillH = fontSize * 1.38;
        ctx.fillStyle =
          isSelected || isHovered ? "rgba(11, 18, 32, 0.94)" : "rgba(11, 18, 32, 0.78)";
        drawRoundedRectPath(
          ctx,
          x - textW / 2,
          labelY - 2 / Math.max(0.5, view.zoom),
          textW,
          pillH,
          3 / Math.max(0.5, view.zoom),
        );
        ctx.fill();
        ctx.fillStyle = isSelected || isHovered ? "#f8fafc" : "#e2e8f0";
        ctx.fillText(text, x, labelY);
      }

      ctx.restore();
    }

    ctx.restore();
  }, [edges, selectedId]);

  const cancelViewAnim = useCallback(() => {
    if (viewAnimRef.current !== null && typeof cancelAnimationFrame === "function") {
      cancelAnimationFrame(viewAnimRef.current);
      viewAnimRef.current = null;
    }
  }, []);

  const animateToView = useCallback(
    (target: ViewportTransform, durationMs = 220) => {
      cancelViewAnim();
      targetViewRef.current = target;
      const start = { ...viewRef.current };
      if (
        typeof requestAnimationFrame !== "function" ||
        typeof performance === "undefined" ||
        durationMs <= 0
      ) {
        viewRef.current = target;
        syncHud();
        draw();
        return;
      }
      setZoomPct(Math.round(target.zoom * 100));
      const t0 = performance.now();
      const tick = (now: number) => {
        const raw = Math.min(1, (now - t0) / durationMs);
        const ease = 1 - Math.pow(1 - raw, 3);
        viewRef.current = {
          zoom: start.zoom + (target.zoom - start.zoom) * ease,
          panX: start.panX + (target.panX - start.panX) * ease,
          panY: start.panY + (target.panY - start.panY) * ease,
        };
        setScrollbars(
          computeScrollbars(
            layoutMapRef.current.values(),
            viewRef.current,
            sizeRef.current.width,
            sizeRef.current.height,
          ),
        );
        draw();
        if (raw < 1) {
          viewAnimRef.current = requestAnimationFrame(tick);
        } else {
          viewAnimRef.current = null;
          syncHud();
        }
      };
      viewAnimRef.current = requestAnimationFrame(tick);
    },
    [cancelViewAnim, draw, syncHud],
  );

  const fitToScreen = useCallback(
    (animate = true) => {
      const { width, height } = sizeRef.current;
      const next = computeFitTransform(layoutMapRef.current.values(), width, height);
      if (animate) {
        animateToView(next, 240);
      } else {
        targetViewRef.current = next;
        viewRef.current = next;
        syncHud();
        draw();
      }
    },
    [animateToView, draw, syncHud],
  );

  const centerNode = useCallback(
    (targetId?: string | null) => {
      const id = targetId ?? selectedId;
      if (!id) return;
      const item = layoutMapRef.current.get(id);
      if (!item) return;
      const { width, height } = sizeRef.current;
      const next = computeCenterTransform(item, width, height, targetViewRef.current.zoom);
      animateToView(next, 260);
    },
    [animateToView, selectedId],
  );

  const zoomAt = useCallback(
    (factor: number, cx?: number, cy?: number, animate = false) => {
      const { width, height } = sizeRef.current;
      const base = animate ? targetViewRef.current : viewRef.current;
      let anchorX = cx;
      let anchorY = cy;
      if (anchorX === undefined || anchorY === undefined) {
        const selected = selectedId ? layoutMapRef.current.get(selectedId) : undefined;
        if (selected) {
          const sx = selected.x * base.zoom + base.panX;
          const sy = selected.y * base.zoom + base.panY;
          if (sx >= 0 && sx <= width && sy >= 0 && sy <= height) {
            anchorX = sx;
            anchorY = sy;
          }
        }
      }
      anchorX = anchorX ?? width / 2;
      anchorY = anchorY ?? height / 2;

      const target = computeZoomAtTransform(base, factor, anchorX, anchorY);
      if (animate) {
        animateToView(target, 160);
      } else {
        cancelViewAnim();
        targetViewRef.current = target;
        viewRef.current = target;
        syncHud();
        draw();
      }
    },
    [animateToView, cancelViewAnim, draw, selectedId, syncHud],
  );

  const animateLayoutTransition = useCallback(
    (
      fromPositions: ReadonlyMap<string, { x: number; y: number }>,
      targetMap: Map<string, LayoutNode>,
      fitAfter: boolean,
    ) => {
      if (nodeAnimRef.current !== null && typeof cancelAnimationFrame === "function") {
        cancelAnimationFrame(nodeAnimRef.current);
        nodeAnimRef.current = null;
      }
      if (
        fromPositions.size === 0 ||
        typeof requestAnimationFrame !== "function" ||
        typeof performance === "undefined"
      ) {
        layoutMapRef.current = targetMap;
        if (fitAfter) fitToScreen(false);
        else {
          syncHud();
          draw();
        }
        return;
      }

      const targets = new Map<string, { x: number; y: number }>();
      for (const [id, item] of targetMap) {
        targets.set(id, { x: item.x, y: item.y });
        const prev = fromPositions.get(id);
        if (prev) {
          item.x = prev.x;
          item.y = prev.y;
        }
      }
      layoutMapRef.current = targetMap;

      const { width, height } = sizeRef.current;
      const targetView = fitAfter
        ? computeFitTransform(
            [...targetMap.values()].map((n) => ({ ...n, ...(targets.get(n.id) ?? {}) })),
            width,
            height,
          )
        : null;
      const startView = { ...viewRef.current };

      const t0 = performance.now();
      const duration = 260;
      const step = (now: number) => {
        const raw = Math.min(1, (now - t0) / duration);
        const ease = 1 - Math.pow(1 - raw, 3);
        for (const [id, item] of layoutMapRef.current) {
          const from = fromPositions.get(id);
          const to = targets.get(id);
          if (from && to) {
            item.x = from.x + (to.x - from.x) * ease;
            item.y = from.y + (to.y - from.y) * ease;
          }
        }
        if (targetView) {
          const nextView = {
            zoom: startView.zoom + (targetView.zoom - startView.zoom) * ease,
            panX: startView.panX + (targetView.panX - startView.panX) * ease,
            panY: startView.panY + (targetView.panY - startView.panY) * ease,
          };
          viewRef.current = nextView;
          targetViewRef.current = nextView;
        }
        syncHud();
        draw();
        if (raw < 1) {
          nodeAnimRef.current = requestAnimationFrame(step);
        } else {
          nodeAnimRef.current = null;
        }
      };
      nodeAnimRef.current = requestAnimationFrame(step);
    },
    [draw, fitToScreen, syncHud],
  );

  const resetLayout = useCallback(() => {
    const prevPositions = new Map<string, { x: number; y: number }>();
    for (const [id, item] of layoutMapRef.current) {
      prevPositions.set(id, { x: item.x, y: item.y });
    }
    const next = buildLayout(nodes, edges, undefined, { mode: layoutMode, spacing });
    animateLayoutTransition(prevPositions, next, true);
  }, [animateLayoutTransition, edges, layoutMode, nodes, spacing]);

  useImperativeHandle(
    canvasRef,
    () => ({
      zoomIn: () => {
        zoomAt(1.24, undefined, undefined, true);
      },
      zoomOut: () => {
        zoomAt(0.8, undefined, undefined, true);
      },
      fitToScreen: () => {
        fitToScreen(true);
      },
      centerNode,
      resetLayout,
    }),
    [centerNode, fitToScreen, resetLayout, zoomAt],
  );

  useEffect(() => {
    return () => {
      cancelViewAnim();
      if (nodeAnimRef.current !== null && typeof cancelAnimationFrame === "function") {
        cancelAnimationFrame(nodeAnimRef.current);
      }
    };
  }, [cancelViewAnim]);

  useEffect(() => {
    const wrap = wrapRef.current;
    if (!wrap) return;
    const updateSize = () => {
      const rect = wrap.getBoundingClientRect();
      if (rect.width > 0 && rect.height > 0) {
        sizeRef.current = { width: rect.width, height: rect.height };
        syncHud();
        draw();
      }
    };
    updateSize();
    if (typeof ResizeObserver === "undefined") return;
    const obs = new ResizeObserver(updateSize);
    obs.observe(wrap);
    return () => {
      obs.disconnect();
    };
  }, [draw, syncHud]);

  const prevStateRef = useRef<{
    layoutNonce: number;
    layoutMode: LayoutMode;
    spacing: number;
  }>({ layoutNonce, layoutMode, spacing });

  useEffect(() => {
    const prevMeta = prevStateRef.current;
    const fullRecompute =
      prevMeta.layoutNonce !== layoutNonce ||
      prevMeta.layoutMode !== layoutMode ||
      prevMeta.spacing !== spacing;
    prevStateRef.current = { layoutNonce, layoutMode, spacing };

    const hadNodes = layoutMapRef.current.size > 0;
    const prevPositions = new Map<string, { x: number; y: number }>();
    for (const [id, item] of layoutMapRef.current) {
      prevPositions.set(id, { x: item.x, y: item.y });
    }

    const next = buildLayout(nodes, edges, fullRecompute ? undefined : layoutMapRef.current, {
      mode: layoutMode,
      spacing,
    });

    if (!hadNodes) {
      layoutMapRef.current = next;
      fitToScreen(false);
    } else if (fullRecompute) {
      animateLayoutTransition(prevPositions, next, true);
    } else {
      layoutMapRef.current = next;
      syncHud();
      draw();
    }
  }, [
    animateLayoutTransition,
    draw,
    edges,
    fitToScreen,
    layoutMode,
    layoutNonce,
    nodes,
    spacing,
    syncHud,
  ]);

  useEffect(() => {
    draw();
  }, [draw, selectedId]);

  function pointerWorld(e: ReactMouseEvent<HTMLCanvasElement>) {
    const rect = e.currentTarget.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    return { sx, sy, ...screenToWorld(sx, sy, viewRef.current) };
  }

  function handleMouseDown(e: ReactMouseEvent<HTMLCanvasElement>) {
    if (e.button !== 0) return;
    cancelViewAnim();
    const { sx, sy, x, y } = pointerWorld(e);
    const list = [...layoutMapRef.current.values()];
    const hit = hitTestNode(list, x, y, viewRef.current.zoom);
    if (hit) {
      dragRef.current = {
        kind: "node",
        nodeId: hit.id,
        startX: sx,
        startY: sy,
        lastX: sx,
        lastY: sy,
        moved: false,
      };
    } else {
      dragRef.current = {
        kind: "pan",
        startX: sx,
        startY: sy,
        lastX: sx,
        lastY: sy,
        moved: false,
      };
    }
  }

  function handleMouseMove(e: ReactMouseEvent<HTMLCanvasElement>) {
    const rect = e.currentTarget.getBoundingClientRect();
    const sx = e.clientX - rect.left;
    const sy = e.clientY - rect.top;
    const drag = dragRef.current;

    if (drag) {
      const dx = sx - drag.lastX;
      const dy = sy - drag.lastY;
      if (Math.hypot(sx - drag.startX, sy - drag.startY) > 3) {
        drag.moved = true;
      }
      drag.lastX = sx;
      drag.lastY = sy;
      if (drag.kind === "pan") {
        const next = {
          ...viewRef.current,
          panX: viewRef.current.panX + dx,
          panY: viewRef.current.panY + dy,
        };
        viewRef.current = next;
        targetViewRef.current = next;
        syncHud();
        draw();
      } else if (drag.nodeId) {
        const item = layoutMapRef.current.get(drag.nodeId);
        if (item) {
          item.x += dx / viewRef.current.zoom;
          item.y += dy / viewRef.current.zoom;
          item.pinned = true;
          syncHud();
          draw();
        }
      }
      return;
    }

    const world = screenToWorld(sx, sy, viewRef.current);
    const hit = hitTestNode(
      [...layoutMapRef.current.values()],
      world.x,
      world.y,
      viewRef.current.zoom,
    );
    const nextHover = hit?.id ?? null;
    if (hoveredIdRef.current !== nextHover) {
      hoveredIdRef.current = nextHover;
      draw();
    }
    setTooltip(hit ? { x: e.clientX, y: e.clientY, node: hit.node } : null);
  }

  function handleMouseUp() {
    const drag = dragRef.current;
    dragRef.current = null;
    if (!drag || drag.moved) return;
    if (drag.kind === "node" && drag.nodeId) {
      onSelect(drag.nodeId);
    } else if (drag.kind === "pan") {
      onSelect(null);
    }
  }

  function handleDoubleClick(e: ReactMouseEvent<HTMLCanvasElement>) {
    const { x, y } = pointerWorld(e);
    const hit = hitTestNode([...layoutMapRef.current.values()], x, y, viewRef.current.zoom);
    if (hit) {
      onSelect(hit.id);
      onExpand(hit.id);
    }
  }

  useEffect(() => {
    const wrap = wrapRef.current;
    const canvas = elRef.current;
    if (!wrap || !canvas) return;
    const onWheel = (e: WheelEvent) => {
      e.preventDefault();
      e.stopPropagation();
      // Shift+Wheel or pure horizontal trackpad swipe pans cleanly without zoom conflict.
      if (e.shiftKey || (Math.abs(e.deltaX) > Math.abs(e.deltaY) * 1.4 && !e.ctrlKey)) {
        cancelViewAnim();
        const panDx = e.shiftKey && e.deltaX === 0 ? -e.deltaY : -e.deltaX;
        const panDy = e.shiftKey ? 0 : -e.deltaY;
        const next = {
          ...viewRef.current,
          panX: viewRef.current.panX + panDx,
          panY: viewRef.current.panY + panDy,
        };
        viewRef.current = next;
        targetViewRef.current = next;
        syncHud();
        draw();
        return;
      }

      if (e.deltaY === 0) return;
      const rect = canvas.getBoundingClientRect();
      const sx = e.clientX - rect.left;
      const sy = e.clientY - rect.top;
      const factor = wheelDeltaToZoomFactor(e.deltaY, e.deltaMode);
      if (factor !== 1) {
        zoomAt(factor, sx, sy, false);
      }
    };
    wrap.addEventListener("wheel", onWheel, { passive: false });
    return () => {
      wrap.removeEventListener("wheel", onWheel);
    };
  }, [cancelViewAnim, draw, syncHud, zoomAt]);

  function handleKeyDown(e: ReactKeyboardEvent<HTMLCanvasElement>) {
    const step = 64;
    switch (e.key) {
      case "ArrowLeft":
        e.preventDefault();
        animateToView({ ...viewRef.current, panX: viewRef.current.panX + step }, 120);
        break;
      case "ArrowRight":
        e.preventDefault();
        animateToView({ ...viewRef.current, panX: viewRef.current.panX - step }, 120);
        break;
      case "ArrowUp":
        e.preventDefault();
        animateToView({ ...viewRef.current, panY: viewRef.current.panY + step }, 120);
        break;
      case "ArrowDown":
        e.preventDefault();
        animateToView({ ...viewRef.current, panY: viewRef.current.panY - step }, 120);
        break;
      case "+":
      case "=":
        e.preventDefault();
        zoomAt(1.2, undefined, undefined, true);
        break;
      case "-":
        e.preventDefault();
        zoomAt(0.83, undefined, undefined, true);
        break;
      case "0":
        e.preventDefault();
        fitToScreen(true);
        break;
    }
  }

  function startScrollbarDrag(axis: "h" | "v", downEvent: ReactMouseEvent<HTMLDivElement>) {
    downEvent.preventDefault();
    downEvent.stopPropagation();
    cancelViewAnim();
    const track = downEvent.currentTarget.parentElement;
    if (!track) return;
    const rect = track.getBoundingClientRect();
    let lastClient = axis === "h" ? downEvent.clientX : downEvent.clientY;
    const snap = computeScrollbars(
      layoutMapRef.current.values(),
      viewRef.current,
      sizeRef.current.width,
      sizeRef.current.height,
    );

    const onMove = (ev: MouseEvent) => {
      const cur = axis === "h" ? ev.clientX : ev.clientY;
      const deltaPx = cur - lastClient;
      lastClient = cur;
      const trackLen = Math.max(1, axis === "h" ? rect.width : rect.height);
      const worldSpan = axis === "h" ? snap.totalWidth : snap.totalHeight;
      const worldDelta = (deltaPx / trackLen) * worldSpan;
      if (axis === "h") {
        const next = {
          ...viewRef.current,
          panX: viewRef.current.panX - worldDelta * viewRef.current.zoom,
        };
        viewRef.current = next;
        targetViewRef.current = next;
      } else {
        const next = {
          ...viewRef.current,
          panY: viewRef.current.panY - worldDelta * viewRef.current.zoom,
        };
        viewRef.current = next;
        targetViewRef.current = next;
      }
      syncHud();
      draw();
    };
    const onUp = () => {
      window.removeEventListener("mousemove", onMove);
      window.removeEventListener("mouseup", onUp);
    };
    window.addEventListener("mousemove", onMove);
    window.addEventListener("mouseup", onUp);
  }

  function handleTrackClick(axis: "h" | "v", e: ReactMouseEvent<HTMLDivElement>) {
    if (e.target !== e.currentTarget) return;
    const rect = e.currentTarget.getBoundingClientRect();
    const ratio =
      axis === "h"
        ? (e.clientX - rect.left) / Math.max(1, rect.width)
        : (e.clientY - rect.top) / Math.max(1, rect.height);
    const { width, height } = sizeRef.current;
    if (axis === "h") {
      const targetWorldX = scrollbars.minX + ratio * scrollbars.totalWidth;
      animateToView(
        { ...viewRef.current, panX: width / 2 - targetWorldX * viewRef.current.zoom },
        180,
      );
    } else {
      const targetWorldY = scrollbars.minY + ratio * scrollbars.totalHeight;
      animateToView(
        { ...viewRef.current, panY: height / 2 - targetWorldY * viewRef.current.zoom },
        180,
      );
    }
  }

  return (
    <div ref={wrapRef} className="kg-canvas-wrap">
      <canvas
        ref={elRef}
        className="kg-canvas"
        tabIndex={0}
        aria-label="Knowledge Graph network canvas"
        onMouseDown={handleMouseDown}
        onMouseMove={handleMouseMove}
        onMouseUp={handleMouseUp}
        onMouseLeave={() => {
          dragRef.current = null;
          if (hoveredIdRef.current !== null) {
            hoveredIdRef.current = null;
            draw();
          }
          setTooltip(null);
        }}
        onDoubleClick={handleDoubleClick}
        onKeyDown={handleKeyDown}
      />

      {/* Virtual horizontal & vertical workspace scrollbars */}
      <div
        className="kg-scrollbar kg-scrollbar-h"
        role="scrollbar"
        aria-label="Horizontal graph scroll"
        aria-orientation="horizontal"
        aria-valuenow={Math.round(scrollbars.hThumbLeftPct)}
        aria-valuemin={0}
        aria-valuemax={100}
        onMouseDown={(e) => {
          handleTrackClick("h", e);
        }}
      >
        <div
          className="kg-scrollbar-thumb"
          style={{
            left: `${String(scrollbars.hThumbLeftPct)}%`,
            width: `${String(scrollbars.hThumbWidthPct)}%`,
          }}
          onMouseDown={(e) => {
            startScrollbarDrag("h", e);
          }}
        />
      </div>

      <div
        className="kg-scrollbar kg-scrollbar-v"
        role="scrollbar"
        aria-label="Vertical graph scroll"
        aria-orientation="vertical"
        aria-valuenow={Math.round(scrollbars.vThumbTopPct)}
        aria-valuemin={0}
        aria-valuemax={100}
        onMouseDown={(e) => {
          handleTrackClick("v", e);
        }}
      >
        <div
          className="kg-scrollbar-thumb"
          style={{
            top: `${String(scrollbars.vThumbTopPct)}%`,
            height: `${String(scrollbars.vThumbHeightPct)}%`,
          }}
          onMouseDown={(e) => {
            startScrollbarDrag("v", e);
          }}
        />
      </div>

      <div className="kg-zoom-readout" aria-label={`Zoom ${String(zoomPct)}%`}>
        {zoomPct}%
      </div>
      {tooltip && (
        <div
          className="chart-tooltip kg-tooltip"
          role="tooltip"
          style={{ left: tooltip.x + 14, top: tooltip.y + 14 }}
        >
          <strong>{tooltip.node.label}</strong>
          <span className="kg-tooltip-kind">{KIND_STYLES[tooltip.node.kind].label}</span>
          {tooltip.node.subtitle && <span className="muted">{tooltip.node.subtitle}</span>}
        </div>
      )}
    </div>
  );
}
