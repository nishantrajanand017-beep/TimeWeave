import { describeStatus } from "./core.js";

const state = document.getElementById("state");
const detail = document.getElementById("detail");
const toggle = document.getElementById("toggle");

async function refresh() {
  let result;
  try {
    result = await chrome.runtime.sendMessage({ type: "popup-status" });
  } catch (e) {
    result = { pausedHere: false, error: e instanceof Error ? e.message : String(e) };
  }
  const view = describeStatus(result ?? { pausedHere: false, error: "no response" });
  state.textContent = view.label;
  state.dataset.tone = view.tone;
  detail.textContent = view.detail;
  toggle.textContent = result?.pausedHere ? "Resume" : "Pause";
}

toggle.addEventListener("click", async () => {
  const { paused } = await chrome.storage.local.get({ paused: false });
  await chrome.storage.local.set({ paused: !paused });
  await refresh();
});

void refresh();
