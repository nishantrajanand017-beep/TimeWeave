import { useEffect, useState } from "react";

/**
 * Shown while the local model works: elapsed seconds and a way to stop
 * waiting (the request may still finish in the background; its result is
 * then ignored).
 */
export function Waiting({ children, onStop }: { children: string; onStop: () => void }) {
  const [started] = useState(() => Date.now());
  const [now, setNow] = useState(started);
  useEffect(() => {
    const id = window.setInterval(() => {
      setNow(Date.now());
    }, 1000);
    return () => {
      window.clearInterval(id);
    };
  }, []);
  const seconds = Math.floor((now - started) / 1000);
  return (
    <div className="waiting" role="status">
      <span className="muted">
        {children} {seconds > 0 ? `${String(seconds)} s` : ""}
        {seconds >= 20 ? " · The first request can take a minute while the model loads." : ""}
      </span>
      <button type="button" className="button" onClick={onStop}>
        Stop waiting
      </button>
    </div>
  );
}

export const STOPPED_WAITING =
  "Stopped waiting for the local model. If Ollama is stuck, restarting it usually helps.";
