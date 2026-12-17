import { useState } from "react";
import { AnalyticsView } from "../views/AnalyticsView";
import { KnowledgeGraphView } from "../views/KnowledgeGraphView";
import { MemoryView } from "../views/MemoryView";
import { ProjectsView } from "../views/ProjectsView";
import { PrivacyView } from "../views/PrivacyView";
import { ScreenshotsView } from "../views/ScreenshotsView";
import { SearchView } from "../views/SearchView";
import { SettingsView } from "../views/SettingsView";
import { TimelineView } from "../views/TimelineView";
import { CaptureProvider } from "./CaptureProvider";
import { Sidebar } from "./Sidebar";
import { StatusBar } from "./StatusBar";
import type { TimelineTarget } from "./navigation";
import type { ViewId } from "./views";

function renderView(
  view: ViewId,
  target: TimelineTarget | null,
  openTimeline: (t: Omit<TimelineTarget, "nonce">) => void,
) {
  switch (view) {
    case "timeline":
      return <TimelineView key={target?.nonce ?? 0} target={target} />;
    case "analytics":
      return <AnalyticsView onOpenTimeline={openTimeline} />;
    case "memory":
      return <MemoryView onOpenTimeline={openTimeline} />;
    case "search":
      return <SearchView />;
    case "screenshots":
      return <ScreenshotsView />;
    case "projects":
      return <ProjectsView />;
    case "graph":
      return <KnowledgeGraphView onOpenTimeline={openTimeline} />;
    case "privacy":
      return <PrivacyView />;
    case "settings":
      return <SettingsView />;
  }
}

export function App() {
  const [view, setView] = useState<ViewId>("timeline");
  const [target, setTarget] = useState<TimelineTarget | null>(null);
  const openTimeline = (t: Omit<TimelineTarget, "nonce">) => {
    setTarget((prev) => ({ ...t, nonce: (prev?.nonce ?? 0) + 1 }));
    setView("timeline");
  };
  const navigate = (v: ViewId) => {
    if (v === "timeline") setTarget(null);
    setView(v);
  };

  return (
    <CaptureProvider>
      <div className="shell">
        <Sidebar active={view} onNavigate={navigate} />
        <main className="shell-main" aria-label="Content">
          {renderView(view, target, openTimeline)}
        </main>
        <StatusBar />
      </div>
    </CaptureProvider>
  );
}
