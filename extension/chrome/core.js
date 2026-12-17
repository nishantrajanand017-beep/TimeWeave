// Pure helpers shared by the service worker and the popup (tested with vitest).

/** Native-messaging host registered by the Digital Time Machine app. */
export const HOST = "app.digitaltimemachine.browser";
export const PROTOCOL_VERSION = 1;

/** Only regular web pages in normal (non-incognito) windows are reported. */
export function isRecordable(tab) {
  return (
    Boolean(tab) &&
    tab.incognito !== true &&
    typeof tab.url === "string" &&
    /^https?:\/\//i.test(tab.url)
  );
}

/**
 * Address without credentials, query string or fragment. Query strings often
 * hold search terms, tokens or form values, so they never leave the browser.
 */
export function stripUrl(url) {
  try {
    const u = new URL(url);
    u.username = "";
    u.password = "";
    u.search = "";
    u.hash = "";
    return u.toString();
  } catch {
    return null;
  }
}

/** Build an event message, or null if the tab must not be reported. */
export function makeEvent(kind, tab, now) {
  if (!isRecordable(tab)) return null;
  const url = stripUrl(tab.url);
  if (url === null) return null;
  return {
    type: "event",
    v: PROTOCOL_VERSION,
    kind,
    url,
    title: typeof tab.title === "string" ? tab.title.slice(0, 512) : "",
    tab_id: Number.isInteger(tab.id) && tab.id >= 0 ? tab.id : 0,
    incognito: false,
    ts: now,
  };
}

/** Drops an event that repeats the previously sent page (same URL and title). */
export class Deduper {
  #last = null;

  shouldSend(event) {
    const key = `${event.url}\n${event.title}`;
    if (key === this.#last) return false;
    this.#last = key;
    return true;
  }

  reset() {
    this.#last = null;
  }
}

/**
 * Human-readable state for the popup.
 * @param {{pausedHere: boolean, reply?: object|null, error?: string|null}} s
 * @returns {{label: string, detail: string, tone: "ok"|"paused"|"off"|"error"}}
 */
export function describeStatus({ pausedHere, reply, error }) {
  if (pausedHere) {
    return {
      label: "Paused in this browser",
      detail: "Nothing is sent until you resume.",
      tone: "paused",
    };
  }
  if (error) {
    if (/not found|not installed|forbidden/i.test(error)) {
      return {
        label: "Not connected",
        detail: "Turn on Browser activity in Digital Time Machine → Settings.",
        tone: "off",
      };
    }
    if (/app_not_running|app_unavailable/i.test(error)) {
      return {
        label: "App not reachable",
        detail:
          "Open Digital Time Machine and check that Browser activity is turned on in Settings.",
        tone: "off",
      };
    }
    return { label: "Connection problem", detail: error, tone: "error" };
  }
  const status = reply?.status;
  if (!status) return { label: "Connecting…", detail: "", tone: "off" };
  if (!status.enabled) {
    return {
      label: "Turned off in the app",
      detail: "Enable it in Settings → Browser activity.",
      tone: "off",
    };
  }
  if (status.paused) {
    return {
      label: "Paused in the app",
      detail: "Resume in Settings → Browser activity.",
      tone: "paused",
    };
  }
  if (!status.recording) {
    return { label: "App is not recording", detail: "Start recording in the app.", tone: "paused" };
  }
  return {
    label: "Recording browser activity",
    detail: "Page address and title only.",
    tone: "ok",
  };
}
