import { useState } from "react";
import { formatTime } from "../lib/format";
import { call, toCommandError } from "../lib/ipc";
import type { ScreenshotRecord } from "../contracts/records";
import { Icon } from "./Icon";

/**
 * The only way a screenshot is ever taken: the user clicks this button.
 * The app window hides for a moment so it is not in the picture.
 */
export function TakeScreenshotButton({ onTaken }: { onTaken?: (shot: ScreenshotRecord) => void }) {
  const [busy, setBusy] = useState(false);
  const [message, setMessage] = useState<{ ok: boolean; text: string } | null>(null);

  async function take() {
    setBusy(true);
    setMessage(null);
    try {
      const shot = await call("take_screenshot");
      setMessage({ ok: true, text: `Screenshot saved at ${formatTime(shot.captured_at)}.` });
      onTaken?.(shot);
    } catch (e: unknown) {
      setMessage({ ok: false, text: toCommandError(e).message });
    } finally {
      setBusy(false);
    }
  }

  return (
    <span className="screenshot-action">
      <button
        type="button"
        className="button"
        disabled={busy}
        onClick={() => {
          void take();
        }}
      >
        <Icon name="camera" /> {busy ? "Taking…" : "Take screenshot"}
      </button>
      {message && (
        <span
          className={message.ok ? "action-status" : "action-status inline-error"}
          role={message.ok ? "status" : "alert"}
        >
          {message.text}
        </span>
      )}
    </span>
  );
}
