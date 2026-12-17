// Service worker: reports tab activations and page loads to the local app.
// No content scripts, no page access: only the tab's URL and title, which
// the "tabs" permission exposes.

import { Deduper, HOST, PROTOCOL_VERSION, makeEvent } from "./core.js";

const dedupe = new Deduper();
let port = null;
let lastError = null;
let lastReply = null;
/** Resolvers for requests in flight; the host answers in order. */
const waiting = [];

function connect() {
  port = chrome.runtime.connectNative(HOST);
  port.onMessage.addListener((reply) => {
    lastReply = reply;
    lastError = reply && reply.ok === false ? String(reply.error ?? "error") : null;
    waiting.shift()?.resolve(reply);
  });
  port.onDisconnect.addListener(() => {
    lastError = chrome.runtime.lastError?.message ?? "disconnected";
    port = null;
    dedupe.reset();
    while (waiting.length > 0) waiting.shift().reject(new Error(lastError));
  });
}

function request(message) {
  return new Promise((resolve, reject) => {
    try {
      if (port === null) connect();
      waiting.push({ resolve, reject });
      port.postMessage(message);
    } catch (e) {
      waiting.pop();
      lastError = e instanceof Error ? e.message : String(e);
      reject(new Error(lastError));
    }
  });
}

async function pausedHere() {
  const { paused } = await chrome.storage.local.get({ paused: false });
  return paused === true;
}

async function report(kind, tab) {
  if (await pausedHere()) return;
  const event = makeEvent(kind, tab, Date.now());
  if (event === null || !dedupe.shouldSend(event)) return;
  try {
    await request(event);
  } catch {
    // Not connected (app closed or integration off); the popup shows why.
  }
}

chrome.tabs.onActivated.addListener(({ tabId }) => {
  chrome.tabs.get(tabId).then(
    (tab) => report("activation", tab),
    () => {},
  );
});

chrome.tabs.onUpdated.addListener((_tabId, change, tab) => {
  if (tab.active && (change.status === "complete" || typeof change.title === "string")) {
    void report("navigation", tab);
  }
});

chrome.windows.onFocusChanged.addListener((windowId) => {
  if (windowId === chrome.windows.WINDOW_ID_NONE) return;
  chrome.tabs.query({ active: true, windowId }).then(
    ([tab]) => {
      if (tab) void report("activation", tab);
    },
    () => {},
  );
});

async function updateBadge() {
  const paused = await pausedHere();
  await chrome.action.setBadgeText({ text: paused ? "off" : "" });
  await chrome.action.setBadgeBackgroundColor({ color: "#6b6f77" });
}

chrome.storage.onChanged.addListener((changes) => {
  if ("paused" in changes) {
    dedupe.reset();
    void updateBadge();
  }
});
chrome.runtime.onStartup.addListener(() => void updateBadge());
chrome.runtime.onInstalled.addListener(() => void updateBadge());

// Popup asks for the current state.
chrome.runtime.onMessage.addListener((message, sender, sendResponse) => {
  if (sender.id !== chrome.runtime.id || message?.type !== "popup-status") return false;
  (async () => {
    const paused = await pausedHere();
    try {
      const reply = await request({ type: "status", v: PROTOCOL_VERSION });
      sendResponse({ pausedHere: paused, reply, error: reply.ok === false ? reply.error : null });
    } catch (e) {
      sendResponse({
        pausedHere: paused,
        reply: lastReply,
        error: e instanceof Error ? e.message : String(e),
      });
    }
  })();
  return true;
});
