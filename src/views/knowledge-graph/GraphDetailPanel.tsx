import { Fragment } from "react";
import { Icon } from "../../components/Icon";
import type { GraphEdge, GraphNode } from "../../contracts/records";
import { formatDateTime, formatDuration } from "../../lib/format";
import { categoryBadgeText } from "./graphIcons";
import { KIND_STYLES, timelineTargetForNode } from "./graphModel";
import type { TimelineTarget } from "../../app/navigation";

interface ConnectedEntry {
  node: GraphNode;
  relation: string;
  weight: number;
}

export function GraphDetailPanel({
  node,
  nodesById,
  edges,
  collapsibleCount,
  expanding,
  expandMessage,
  onSelect,
  onExpand,
  onCollapse,
  onCenter,
  onFocusNode,
  onOpenTimeline,
  onClose,
}: {
  node: GraphNode;
  nodesById: ReadonlyMap<string, GraphNode>;
  edges: readonly GraphEdge[];
  collapsibleCount: number;
  expanding: boolean;
  expandMessage: string | null;
  onSelect: (id: string) => void;
  onExpand: (id: string) => void;
  onCollapse: (id: string) => void;
  onCenter: (id: string) => void;
  onFocusNode: (id: string) => void;
  onOpenTimeline: (t: Omit<TimelineTarget, "nonce">) => void;
  onClose: () => void;
}) {
  const style = KIND_STYLES[node.kind];
  const timelineTarget = timelineTargetForNode(node);

  const connections: ConnectedEntry[] = [];
  const seen = new Set<string>();
  for (const e of edges) {
    const otherId = e.source === node.id ? e.target : e.target === node.id ? e.source : null;
    if (!otherId || seen.has(otherId)) continue;
    const other = nodesById.get(otherId);
    if (!other) continue;
    seen.add(otherId);
    connections.push({ node: other, relation: e.label, weight: e.weight });
  }
  connections.sort((a, b) => b.weight - a.weight || a.node.label.localeCompare(b.node.label));

  return (
    <aside className="detail-panel kg-detail-panel" aria-label="Node details">
      <div className="detail-header">
        <span className="kg-kind-pill" style={{ borderColor: style.color, color: style.border }}>
          <span className="kg-kind-dot" style={{ background: style.color }} />
          {style.label}
        </span>
        <button
          type="button"
          className="button button-icon"
          aria-label="Close node details"
          onClick={onClose}
        >
          <Icon name="close" />
        </button>
      </div>

      <p className="detail-title kg-detail-label">{node.label}</p>
      {node.subtitle && <p className="muted kg-detail-sub">{node.subtitle}</p>}

      <div className="kg-detail-actions">
        <button
          type="button"
          className="button"
          onClick={() => {
            onCenter(node.id);
          }}
        >
          Center
        </button>
        <button
          type="button"
          className="button"
          onClick={() => {
            onFocusNode(node.id);
          }}
        >
          Focus
        </button>
        <button
          type="button"
          className="button"
          disabled={expanding}
          onClick={() => {
            onExpand(node.id);
          }}
        >
          {expanding ? "Expanding…" : "Expand"}
        </button>
        <button
          type="button"
          className="button"
          disabled={collapsibleCount === 0}
          onClick={() => {
            onCollapse(node.id);
          }}
        >
          Collapse ({collapsibleCount})
        </button>
        {timelineTarget && (
          <button
            type="button"
            className="button button-primary"
            onClick={() => {
              onOpenTimeline(timelineTarget);
            }}
          >
            Open in Timeline
          </button>
        )}
      </div>

      {expandMessage && <p className="muted kg-expand-note">{expandMessage}</p>}

      <dl className="detail-fields">
        {node.timestamp !== null && (
          <>
            <dt>Recorded</dt>
            <dd>{formatDateTime(node.timestamp)}</dd>
          </>
        )}
        {node.active_ms > 0 && (
          <>
            <dt>Active time</dt>
            <dd>{formatDuration(node.active_ms)}</dd>
          </>
        )}
        <dt>Records</dt>
        <dd>{node.count}</dd>
        {node.metadata.map((m) => (
          <Fragment key={`${m.key}:${m.value}`}>
            <dt>{m.key}</dt>
            <dd className="break">{m.value}</dd>
          </Fragment>
        ))}
      </dl>

      <h3 className="detail-section">Connected nodes ({connections.length})</h3>
      {connections.length === 0 ? (
        <p className="muted">No connected nodes currently visible. Click Expand to load links.</p>
      ) : (
        <ul className="kg-conn-list">
          {connections.map(({ node: other, relation, weight }) => {
            const oStyle = KIND_STYLES[other.kind];
            return (
              <li key={other.id}>
                <button
                  type="button"
                  className="kg-conn-item"
                  onClick={() => {
                    onSelect(other.id);
                  }}
                >
                  <span
                    className="kg-conn-badge"
                    style={{ background: oStyle.color }}
                    aria-hidden="true"
                  >
                    {categoryBadgeText(other.kind)}
                  </span>
                  <span className="kg-conn-main">
                    <span className="truncate">{other.label}</span>
                    <span className="muted kg-conn-rel">
                      {relation}
                      {weight > 1 ? ` · ${String(weight)}` : ""}
                    </span>
                  </span>
                </button>
              </li>
            );
          })}
        </ul>
      )}
    </aside>
  );
}
