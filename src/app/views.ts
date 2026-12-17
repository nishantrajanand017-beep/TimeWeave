import type { IconName } from "../components/Icon";

export type ViewId =
  | "timeline"
  | "analytics"
  | "memory"
  | "search"
  | "screenshots"
  | "projects"
  | "graph"
  | "privacy"
  | "settings";

export interface ViewDefinition {
  id: ViewId;
  label: string;
  icon: IconName;
}

/** Primary navigation, in display order. Timeline is the default view. */
export const PRIMARY_VIEWS: readonly ViewDefinition[] = [
  { id: "timeline", label: "Timeline", icon: "timeline" },
  { id: "analytics", label: "Analytics", icon: "chart" },
  { id: "memory", label: "Ask", icon: "memory" },
  { id: "search", label: "Search", icon: "search" },
  { id: "screenshots", label: "Screenshots", icon: "camera" },
  { id: "projects", label: "Projects", icon: "folder" },
  { id: "graph", label: "Knowledge Graph", icon: "graph" },
];

export const SECONDARY_VIEWS: readonly ViewDefinition[] = [
  { id: "privacy", label: "Privacy", icon: "shield" },
  { id: "settings", label: "Settings", icon: "settings" },
];
