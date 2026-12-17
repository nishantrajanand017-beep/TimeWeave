import { type SubmitEvent, useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { TimelineTarget } from "../app/navigation";
import { EmptyState } from "../components/EmptyState";
import { Icon } from "../components/Icon";
import type { GraphNode, GraphNodeKind, KnowledgeGraph } from "../contracts/records";
import { addDays, startOfDay } from "../lib/date";
import { call, toCommandError } from "../lib/ipc";
import { fromInputDate, toInputDate } from "../lib/ranges";
import { GraphCanvas, type GraphCanvasHandle } from "./knowledge-graph/GraphCanvas";
import { GraphDetailPanel } from "./knowledge-graph/GraphDetailPanel";
import type { LayoutMode } from "./knowledge-graph/graphLayout";
import {
  countForSidebarCategory,
  getCollapsibleLeafIds,
  KIND_STYLES,
  mergeKnowledgeGraphs,
  SIDEBAR_CATEGORIES,
  sidebarCategoryById,
  type SidebarCategoryId,
} from "./knowledge-graph/graphModel";

type RangePreset = "all" | "today" | "7d" | "30d" | "custom";

const MAX_CUSTOM_DAYS = 92;
const ALL_KINDS: readonly GraphNodeKind[] = [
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

function computeDateBounds(
  preset: RangePreset,
  customFrom: string,
  customTo: string,
): { start: number | null; end: number | null } | string {
  if (preset === "all") return { start: null, end: null };
  const today = startOfDay(new Date());
  const tomorrow = addDays(today, 1);
  if (preset === "today") return { start: today.getTime(), end: tomorrow.getTime() };
  if (preset === "7d") return { start: addDays(today, -6).getTime(), end: tomorrow.getTime() };
  if (preset === "30d") return { start: addDays(today, -29).getTime(), end: tomorrow.getTime() };

  const f = fromInputDate(customFrom);
  const t = fromInputDate(customTo);
  if (!f || !t) return "Choose a start and end date.";
  if (t < f) return "The end date is before the start date.";
  const end = addDays(t, 1);
  const spanDays = Math.round((end.getTime() - f.getTime()) / 86_400_000);
  if (spanDays > MAX_CUSTOM_DAYS) {
    return `Choose at most ${String(MAX_CUSTOM_DAYS)} days.`;
  }
  return { start: f.getTime(), end: end.getTime() };
}

export function KnowledgeGraphView({
  onOpenTimeline,
}: {
  onOpenTimeline: (t: Omit<TimelineTarget, "nonce">) => void;
}) {
  const [sidebarOpen, setSidebarOpen] = useState(true);
  const [sidebarCategory, setSidebarCategory] = useState<SidebarCategoryId>("all");
  const [kindFilter, setKindFilter] = useState<GraphNodeKind | null>(null);
  const [includeConnected, setIncludeConnected] = useState(true);
  const [preset, setPreset] = useState<RangePreset>("all");
  const [custom, setCustom] = useState(() => {
    const today = startOfDay(new Date());
    return { from: toInputDate(addDays(today, -6)), to: toInputDate(today) };
  });
  const [searchDraft, setSearchDraft] = useState("");
  const [searchSubmitted, setSearchSubmitted] = useState("");
  const [focusNodeId, setFocusNodeId] = useState<string | null>(null);

  const [layoutMode, setLayoutMode] = useState<LayoutMode>("force");
  const [spacing, setSpacing] = useState(1.25);
  const [limitPerKind, setLimitPerKind] = useState(40);

  const [graph, setGraph] = useState<KnowledgeGraph | null>(null);
  const [loading, setLoading] = useState(true);
  const [error, setError] = useState<string | null>(null);
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const [expanding, setExpanding] = useState(false);
  const [expandMessage, setExpandMessage] = useState<string | null>(null);
  const [layoutNonce, setLayoutNonce] = useState(0);
  const [reloadTick, setReloadTick] = useState(0);

  const canvasRef = useRef<GraphCanvasHandle>(null);

  const activeCategories = useMemo<GraphNodeKind[]>(() => {
    if (kindFilter !== null) return [kindFilter];
    return [...sidebarCategoryById(sidebarCategory).kinds];
  }, [kindFilter, sidebarCategory]);

  const bounds = useMemo(
    () => computeDateBounds(preset, custom.from, custom.to),
    [custom.from, custom.to, preset],
  );
  const boundsError = typeof bounds === "string" ? bounds : null;

  useEffect(() => {
    if (typeof bounds === "string") {
      return;
    }
    let cancelled = false;
    void Promise.resolve().then(() => {
      if (!cancelled) {
        setLoading(true);
        setError(null);
        setExpandMessage(null);
      }
    });

    void call("get_knowledge_graph", {
      query: {
        start: bounds.start,
        end: bounds.end,
        categories: focusNodeId ? [] : activeCategories,
        search: focusNodeId || searchSubmitted.trim() === "" ? null : searchSubmitted.trim(),
        focus_node_id: focusNodeId,
        include_connected: includeConnected,
        limit_per_kind: focusNodeId ? Math.max(limitPerKind, 60) : limitPerKind,
      },
    })
      .then((res) => {
        if (cancelled) return;
        setGraph(res);
        setSelectedId((prev) =>
          focusNodeId ? focusNodeId : prev && res.nodes.some((n) => n.id === prev) ? prev : null,
        );
        setLayoutNonce((n) => n + 1);
      })
      .catch((e: unknown) => {
        if (cancelled) return;
        setError(toCommandError(e).message);
      })
      .finally(() => {
        if (!cancelled) setLoading(false);
      });

    return () => {
      cancelled = true;
    };
  }, [
    activeCategories,
    bounds,
    focusNodeId,
    includeConnected,
    limitPerKind,
    reloadTick,
    searchSubmitted,
  ]);

  const nodesById = useMemo(() => {
    const map = new Map<string, GraphNode>();
    for (const n of graph?.nodes ?? []) map.set(n.id, n);
    return map;
  }, [graph]);

  const selectedNode = selectedId ? (nodesById.get(selectedId) ?? null) : null;

  const collapsibleLeaves = useMemo(() => {
    if (!selectedNode || !graph) return new Set<string>();
    return getCollapsibleLeafIds(selectedNode.id, graph.edges);
  }, [graph, selectedNode]);

  const handleSelect = useCallback((id: string | null) => {
    setSelectedId(id);
    setExpandMessage(null);
  }, []);

  const handleExpand = useCallback(
    (nodeId: string) => {
      if (typeof bounds === "string") return;
      setExpanding(true);
      setExpandMessage(null);
      void call("get_knowledge_graph", {
        query: {
          start: bounds.start,
          end: bounds.end,
          categories: [],
          search: null,
          focus_node_id: nodeId,
          include_connected: true,
          limit_per_kind: 60,
        },
      })
        .then((addition) => {
          setGraph((prev) => {
            if (!prev) return addition;
            const merged = mergeKnowledgeGraphs(prev, addition);
            setExpandMessage(
              merged.addedNodes > 0
                ? `Added ${String(merged.addedNodes)} connected node${merged.addedNodes === 1 ? "" : "s"}.`
                : "All recorded connections for this node are already shown.",
            );
            return merged.graph;
          });
        })
        .catch((e: unknown) => {
          setExpandMessage(toCommandError(e).message);
        })
        .finally(() => {
          setExpanding(false);
        });
    },
    [bounds],
  );

  const handleCollapse = useCallback((nodeId: string) => {
    setGraph((prev) => {
      if (!prev) return prev;
      const leaves = getCollapsibleLeafIds(nodeId, prev.edges);
      if (leaves.size === 0) return prev;
      return {
        ...prev,
        nodes: prev.nodes.filter((n) => !leaves.has(n.id)),
        edges: prev.edges.filter((e) => !leaves.has(e.source) && !leaves.has(e.target)),
      };
    });
    setExpandMessage("Collapsed leaf connections.");
  }, []);

  function submitSearch(e: SubmitEvent<HTMLFormElement>) {
    e.preventDefault();
    setFocusNodeId(null);
    setSearchSubmitted(searchDraft);
  }

  const activeCategoryMeta = sidebarCategoryById(sidebarCategory);
  const visibleKinds = useMemo(() => {
    const present = new Set<GraphNodeKind>();
    for (const n of graph?.nodes ?? []) present.add(n.kind);
    return ALL_KINDS.filter((k) => present.has(k));
  }, [graph]);

  const activeError = boundsError ?? error;

  return (
    <section className="kg-page" aria-labelledby="kg-title">
      <h1 id="kg-title" className="visually-hidden">
        Knowledge Graph
      </h1>

      <aside
        className="kg-sidebar"
        data-collapsed={!sidebarOpen || undefined}
        aria-label="Knowledge graph categories"
      >
        <div className="kg-sidebar-head">
          {sidebarOpen && <span className="panel-title">Categories</span>}
          <button
            type="button"
            className="button button-icon"
            aria-label={sidebarOpen ? "Collapse categories" : "Expand categories"}
            onClick={() => {
              setSidebarOpen((v) => !v);
            }}
          >
            <Icon name={sidebarOpen ? "chevronLeft" : "chevronRight"} />
          </button>
        </div>

        {sidebarOpen && (
          <>
            <ul className="kg-cat-list">
              {SIDEBAR_CATEGORIES.map((cat) => {
                const count = countForSidebarCategory(cat.id, graph?.counts ?? null);
                const active = sidebarCategory === cat.id && kindFilter === null && !focusNodeId;

                return (
                  <li key={cat.id}>
                    <button
                      type="button"
                      className="kg-cat-btn"
                      aria-pressed={active}
                      onClick={() => {
                        setFocusNodeId(null);
                        setSidebarCategory(cat.id);
                        setKindFilter(null);
                      }}
                    >
                      <span>{cat.label}</span>
                      {count !== null && <span className="kg-cat-count">{count}</span>}
                    </button>
                  </li>
                );
              })}
            </ul>

            <div className="kg-sidebar-section">
              <span className="panel-title">Node types</span>
              <div className="kg-kind-chips">
                {ALL_KINDS.map((kind) => {
                  const st = KIND_STYLES[kind];
                  const active = kindFilter === kind && !focusNodeId;

                  return (
                    <button
                      key={kind}
                      type="button"
                      className="kg-chip"
                      aria-pressed={active}
                      onClick={() => {
                        setFocusNodeId(null);
                        setKindFilter((prev) => (prev === kind ? null : kind));
                      }}
                    >
                      <span className="kg-kind-dot" style={{ background: st.color }} />
                      <span>{st.label}</span>
                    </button>
                  );
                })}
              </div>
            </div>

            {activeCategories.length > 0 && (
              <label className="kg-toggle">
                <input
                  type="checkbox"
                  checked={includeConnected}
                  onChange={(e) => {
                    setIncludeConnected(e.target.checked);
                  }}
                />
                <span>Show connected neighbors</span>
              </label>
            )}
          </>
        )}
      </aside>

      <div className="kg-workspace">
        <div className="kg-floating-bar" role="region" aria-label="Graph controls">
          <form
            className="kg-search-form"
            role="search"
            onSubmit={(e) => {
              submitSearch(e);
            }}
          >
            <input
              className="input"
              type="search"
              aria-label="Search graph"
              placeholder="Search apps, projects, websites, files…"
              maxLength={200}
              value={searchDraft}
              onChange={(e) => {
                const v = e.target.value;
                setSearchDraft(v);
                if (v === "" && searchSubmitted !== "") setSearchSubmitted("");
              }}
            />
            <button type="submit" className="button button-primary">
              Search
            </button>
          </form>

          <div className="kg-range-group">
            <select
              className="input"
              aria-label="Date range"
              value={preset}
              onChange={(e) => {
                setPreset(e.target.value as RangePreset);
              }}
            >
              <option value="all">All time</option>
              <option value="today">Today</option>
              <option value="7d">Last 7 days</option>
              <option value="30d">Last 30 days</option>
              <option value="custom">Custom range</option>
            </select>

            {preset === "custom" && (
              <>
                <input
                  className="input input-date"
                  type="date"
                  aria-label="From date"
                  max={toInputDate(new Date())}
                  value={custom.from}
                  onChange={(e) => {
                    setCustom({ ...custom, from: e.target.value });
                  }}
                />
                <input
                  className="input input-date"
                  type="date"
                  aria-label="To date"
                  max={toInputDate(new Date())}
                  value={custom.to}
                  onChange={(e) => {
                    setCustom({ ...custom, to: e.target.value });
                  }}
                />
              </>
            )}

            <select
              className="input"
              aria-label="Layout mode"
              value={layoutMode}
              onChange={(e) => {
                setLayoutMode(e.target.value as LayoutMode);
              }}
            >
              <option value="force">Force layout</option>
              <option value="clustered">Clustered layout</option>
              <option value="layered">Layered layout</option>
            </select>

            <select
              className="input"
              aria-label="Node density"
              value={limitPerKind}
              onChange={(e) => {
                setLimitPerKind(Number(e.target.value));
              }}
            >
              <option value={30}>Compact (30/type)</option>
              <option value={40}>Balanced (40/type)</option>
              <option value={100}>Expanded (100/type)</option>
              <option value={200}>Maximum (200/type)</option>
            </select>
          </div>

          <label className="kg-spacing-control">
            <span className="kg-spacing-label">Spacing</span>
            <input
              type="range"
              aria-label="Node spacing"
              min={0.75}
              max={2.4}
              step={0.15}
              value={spacing}
              onChange={(e) => {
                setSpacing(Number(e.target.value));
              }}
            />
          </label>

          <div className="kg-toolbar-actions" role="group" aria-label="Viewport controls">
            <button
              type="button"
              className="button"
              aria-label="Zoom in"
              onClick={() => {
                canvasRef.current?.zoomIn();
              }}
            >
              +
            </button>
            <button
              type="button"
              className="button"
              aria-label="Zoom out"
              onClick={() => {
                canvasRef.current?.zoomOut();
              }}
            >
              −
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                canvasRef.current?.fitToScreen();
              }}
            >
              Fit
            </button>
            <button
              type="button"
              className="button"
              disabled={!selectedNode}
              onClick={() => {
                canvasRef.current?.centerNode(selectedId);
              }}
            >
              Center
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                canvasRef.current?.resetLayout();
              }}
            >
              Reset layout
            </button>
            <button
              type="button"
              className="button"
              onClick={() => {
                setReloadTick((t) => t + 1);
              }}
            >
              Refresh
            </button>
          </div>

          {focusNodeId && (
            <div className="kg-focus-banner">
              <span>Focused on node neighborhood</span>
              <button
                type="button"
                className="button"
                onClick={() => {
                  setFocusNodeId(null);
                }}
              >
                Show all
              </button>
            </div>
          )}
        </div>

        {activeError && (
          <div className="kg-overlay-state">
            <p className="inline-notice" role="alert">
              {activeError}
            </p>
          </div>
        )}

        {!activeError && loading && !graph && (
          <div className="kg-overlay-state">
            <p className="muted">Loading knowledge graph…</p>
          </div>
        )}

        {!activeError && !loading && graph && graph.nodes.length === 0 && (
          <div className="kg-overlay-state">
            <EmptyState
              title={
                searchSubmitted.trim() !== ""
                  ? "No matching records"
                  : kindFilter !== null
                    ? `No ${KIND_STYLES[kindFilter].label.toLowerCase()} records`
                    : activeCategoryMeta.emptyTitle
              }
            >
              {searchSubmitted.trim() !== ""
                ? "Try a different keyword, clear the search, or widen the date range."
                : activeCategoryMeta.emptyHint}
            </EmptyState>
          </div>
        )}

        {!activeError && graph && graph.nodes.length > 0 && (
          <GraphCanvas
            canvasRef={canvasRef}
            nodes={graph.nodes}
            edges={graph.edges}
            selectedId={selectedId}
            layoutMode={layoutMode}
            spacing={spacing}
            layoutNonce={layoutNonce}
            onSelect={handleSelect}
            onExpand={handleExpand}
          />
        )}

        {graph && graph.nodes.length > 0 && (
          <div className="kg-bottom-hud" aria-label="Graph legend and summary">
            <span className="kg-hud-stats">
              {graph.nodes.length} nodes · {graph.edges.length} connections
              {graph.truncated ? " · Double-click any node to expand" : ""}
            </span>
            <div className="kg-legend">
              {visibleKinds.map((k) => (
                <span key={k} className="kg-legend-item">
                  <span className="kg-kind-dot" style={{ background: KIND_STYLES[k].color }} />
                  {KIND_STYLES[k].label}
                </span>
              ))}
            </div>
          </div>
        )}
      </div>

      {selectedNode && (
        <GraphDetailPanel
          node={selectedNode}
          nodesById={nodesById}
          edges={graph?.edges ?? []}
          collapsibleCount={collapsibleLeaves.size}
          expanding={expanding}
          expandMessage={expandMessage}
          onSelect={handleSelect}
          onExpand={handleExpand}
          onCollapse={handleCollapse}
          onCenter={(id) => {
            canvasRef.current?.centerNode(id);
          }}
          onFocusNode={(id) => {
            setFocusNodeId(id);
          }}
          onOpenTimeline={onOpenTimeline}
          onClose={() => {
            setSelectedId(null);
          }}
        />
      )}
    </section>
  );
}
