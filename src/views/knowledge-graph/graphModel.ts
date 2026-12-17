import type { TimelineTarget } from "../../app/navigation";
import type {
  GraphCategoryCounts,
  GraphEdge,
  GraphNode,
  GraphNodeKind,
  KnowledgeGraph,
} from "../../contracts/records";
import { startOfDay } from "../../lib/date";
import { NO_FILTER } from "../timeline/filters";

export type SidebarCategoryId =
  "all" | "applications" | "projects" | "browser" | "files" | "sessions" | "activity";

export interface SidebarCategory {
  id: SidebarCategoryId;
  label: string;
  kinds: readonly GraphNodeKind[];
  emptyTitle: string;
  emptyHint: string;
}

const DEFAULT_SIDEBAR_CATEGORY: SidebarCategory = {
  id: "all",
  label: "All Activity",
  kinds: [],
  emptyTitle: "No recorded activity yet",
  emptyHint:
    "Start recording or adjust the date range to see applications, websites, projects, files and sessions.",
};

export const SIDEBAR_CATEGORIES: readonly SidebarCategory[] = [
  DEFAULT_SIDEBAR_CATEGORY,
  {
    id: "applications",
    label: "Applications",
    kinds: ["application"],
    emptyTitle: "No applications recorded",
    emptyHint:
      "Applications appear here once foreground windows are recorded while capture is running.",
  },
  {
    id: "projects",
    label: "Projects",
    kinds: ["project"],
    emptyTitle: "No projects recorded",
    emptyHint: "Register a project folder on the Projects page to see it connected here.",
  },
  {
    id: "browser",
    label: "Browser Activity",
    kinds: ["website", "page", "search"],
    emptyTitle: "No browser activity recorded",
    emptyHint:
      "Turn on the Chrome integration in Settings and record while browsing to explore websites, pages and searches.",
  },
  {
    id: "files",
    label: "Files & Folders",
    kinds: ["file", "folder"],
    emptyTitle: "No files or folders recorded",
    emptyHint:
      "Approve a monitored folder on the Privacy page to record file change metadata here.",
  },
  {
    id: "sessions",
    label: "Sessions",
    kinds: ["session"],
    emptyTitle: "No sessions recorded",
    emptyHint: "Sessions appear automatically as you record periods of computer activity.",
  },
  {
    id: "activity",
    label: "Recent Activity",
    kinds: ["activity"],
    emptyTitle: "No recent activities recorded",
    emptyHint: "Recorded window activities appear here while capture is running.",
  },
];

export interface KindStyle {
  label: string;
  color: string;
  border: string;
  baseRadius: number;
}

export const KIND_STYLES: Record<GraphNodeKind, KindStyle> = {
  application: { label: "Application", color: "#3b82f6", border: "#93c5fd", baseRadius: 22 },
  project: { label: "Project", color: "#10b981", border: "#6ee7b7", baseRadius: 21 },
  website: { label: "Website", color: "#06b6d4", border: "#67e8f9", baseRadius: 19 },
  page: { label: "Visited Page", color: "#38bdf8", border: "#bae6fd", baseRadius: 13 },
  search: { label: "Search Activity", color: "#f59e0b", border: "#fde68a", baseRadius: 15 },
  folder: { label: "Folder", color: "#eab308", border: "#fef08a", baseRadius: 17 },
  file: { label: "File", color: "#8b5cf6", border: "#c4b5fd", baseRadius: 14 },
  session: { label: "Session", color: "#ec4899", border: "#f9a8d4", baseRadius: 18 },
  activity: { label: "Activity", color: "#6366f1", border: "#a5b4fc", baseRadius: 12 },
};

export function countForSidebarCategory(
  id: SidebarCategoryId,
  counts: GraphCategoryCounts | null,
): number | null {
  if (!counts) return null;
  switch (id) {
    case "all":
      return (
        counts.applications +
        counts.projects +
        counts.websites +
        counts.pages +
        counts.searches +
        counts.files +
        counts.folders +
        counts.sessions +
        counts.activities
      );
    case "applications":
      return counts.applications;
    case "projects":
      return counts.projects;
    case "browser":
      return counts.websites + counts.pages + counts.searches;
    case "files":
      return counts.files + counts.folders;
    case "sessions":
      return counts.sessions;
    case "activity":
      return counts.activities;
  }
}

export function sidebarCategoryById(id: SidebarCategoryId): SidebarCategory {
  return SIDEBAR_CATEGORIES.find((c) => c.id === id) ?? DEFAULT_SIDEBAR_CATEGORY;
}

/** Merge newly expanded nodes/edges into an existing KnowledgeGraph without duplicates. */
export function mergeKnowledgeGraphs(
  base: KnowledgeGraph,
  addition: KnowledgeGraph,
): { graph: KnowledgeGraph; addedNodes: number } {
  const nodeMap = new Map<string, GraphNode>();
  for (const n of base.nodes) nodeMap.set(n.id, n);
  let addedNodes = 0;
  for (const n of addition.nodes) {
    if (!nodeMap.has(n.id)) addedNodes += 1;
    nodeMap.set(n.id, n);
  }
  const edgeMap = new Map<string, GraphEdge>();
  for (const e of base.edges) edgeMap.set(e.id, e);
  for (const e of addition.edges) edgeMap.set(e.id, e);

  return {
    graph: {
      nodes: [...nodeMap.values()],
      edges: [...edgeMap.values()],
      counts: base.counts,
      truncated: base.truncated || addition.truncated,
    },
    addedNodes,
  };
}

/** Return set of node IDs directly connected to `nodeId` (including `nodeId` itself). */
export function getConnectedIds(nodeId: string, edges: readonly GraphEdge[]): Set<string> {
  const connected = new Set<string>([nodeId]);
  for (const e of edges) {
    if (e.source === nodeId) connected.add(e.target);
    if (e.target === nodeId) connected.add(e.source);
  }
  return connected;
}

/**
 * Find leaf neighbors of `nodeId` whose only edges in the current graph
 * connect to `nodeId`, so collapsing hides them cleanly without breaking
 * connections to other visible hubs.
 */
export function getCollapsibleLeafIds(nodeId: string, edges: readonly GraphEdge[]): Set<string> {
  const neighbors = new Set<string>();
  const degree = new Map<string, Set<string>>();
  for (const e of edges) {
    if (e.source === nodeId) neighbors.add(e.target);
    if (e.target === nodeId) neighbors.add(e.source);
    let sSet = degree.get(e.source);
    if (!sSet) {
      sSet = new Set();
      degree.set(e.source, sSet);
    }
    sSet.add(e.target);
    let tSet = degree.get(e.target);
    if (!tSet) {
      tSet = new Set();
      degree.set(e.target, tSet);
    }
    tSet.add(e.source);
  }
  const leaves = new Set<string>();
  for (const nid of neighbors) {
    const adj = degree.get(nid);
    if (adj && adj.size === 1 && adj.has(nodeId)) {
      leaves.add(nid);
    }
  }
  return leaves;
}

/**
 * Build a TimelineTarget from a GraphNode when the node has enough stored
 * information to jump to the matching timeline day/filter/activity.
 */
export function timelineTargetForNode(node: GraphNode): Omit<TimelineTarget, "nonce"> | null {
  if (node.timestamp === null && node.app_id === null && node.project_id === null) {
    return null;
  }
  const date = startOfDay(new Date(node.timestamp ?? Date.now()));
  if (node.activity_id !== null) {
    return {
      date,
      mode: "day",
      filter: NO_FILTER,
      activityId: node.activity_id,
    };
  }
  if (node.session_id !== null) {
    return {
      date,
      mode: "day",
      filter: { ...NO_FILTER, sessionId: node.session_id },
    };
  }
  if (node.app_id !== null) {
    return {
      date,
      mode: "day",
      filter: { ...NO_FILTER, appId: node.app_id },
    };
  }
  if (node.project_id !== null) {
    return {
      date,
      mode: "day",
      filter: { ...NO_FILTER, projectId: node.project_id },
    };
  }
  return {
    date,
    mode: "day",
    filter: NO_FILTER,
  };
}
