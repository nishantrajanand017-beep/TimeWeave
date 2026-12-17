import { useCommand } from "../lib/useCommand";
import { CAPTURE_LABEL, useCapture } from "./capture";

export function StatusBar() {
  const info = useCommand("get_app_info");
  const { status, error } = useCapture();

  const captureLabel = status ? CAPTURE_LABEL[status.state] : error ? "Backend unavailable" : "…";

  return (
    <footer className="statusbar" role="contentinfo">
      <span className="statusbar-item" data-testid="capture-indicator">
        <span className="status-dot" data-state={status?.state ?? "unknown"} aria-hidden="true" />
        {captureLabel}
      </span>
      {status && status.watched_folders > 0 && (
        <span className="statusbar-item">
          {status.watched_folders} folder{status.watched_folders === 1 ? "" : "s"} monitored
        </span>
      )}
      <span className="statusbar-item">Local only</span>
      <span className="statusbar-spacer" />
      {info.status === "ok" && (
        <span className="statusbar-item">
          v{info.data.version} · {info.data.platform}
        </span>
      )}
    </footer>
  );
}
