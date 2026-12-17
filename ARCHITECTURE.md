# Architecture

This document describes the architecture of Digital Time Machine (DTM) as
established in Phase 0. Sections marked _planned_ describe the intended design
of features not yet built.

## 1. Goals and constraints

| Goal                    | Consequence                                                      |
| ----------------------- | ---------------------------------------------------------------- |
| Private by construction | Forbidden data types are _unrepresentable_, not just disabled.   |
| Local only              | No network code except a loopback-validated Ollama client.       |
| Cross-platform later    | All OS code behind traits in `dtm-platform`.                     |
| Timeline is the product | Data model is an append-only, time-ordered event log.            |
| Maintainable for years  | Small crates with one-way dependencies; contracts are versioned. |

## 2. High-level structure

```
┌──────────────────────────── Frontend (WebView) ────────────────────────────┐
│  Views: Timeline · Analytics · Search · Screenshots · Projects · Privacy · │
│         Settings                                                           │
│  src/lib/ipc.ts  ── typed `call()` over CommandMap (src/contracts)         │
└───────────────────────────────────┬────────────────────────────────────────┘
                                    │ Tauri IPC (allow-listed commands only)
┌───────────────────────────────────▼────────────────────────────────────────┐
│  src-tauri  (app shell)  commands/* → validate → domain crates             │
│  AppState → dtm-runtime (validation, composition)  · exit → shutdown      │
└───┬──────────┬──────────┬───────────┬──────────┬─────────┬─────────┬───────┘
    │          │          │           │          │         │         │
 capture → privacy → processing → storage ← search ← ai     screenshot
    │                                                         │
    └────────────────────── platform ─────────────────────────┘
                              │
                     Windows │ macOS* │ Linux*      (* planned)

                 all crates depend on  ──►  dtm-core (contracts, errors)
```

### Event flow (Phase 1)

```
Windows (foreground window, idle time, process exit)   notify (approved folders)   git CLI (registered repos)
        │ polled every poll_interval                     │ OS notifications            │ polled every 60 s
        ▼                                                ▼                             ▼
  WindowTracker ─ debounce, idle, dedupe      noise filter · rename pairing · dedupe   HEAD/branch change
        └────────────────────────────┬───────────────────────────────────────────┘
                                     ▼  ActivityEvent (dtm-core, schema v2)
  CaptureEngine (dtm-capture) ── PrivacyGate (dtm-privacy): pause / excluded app / title /
                                     │      private browsing / outside approved roots / excluded folder
                                     │  dropped → discarded in memory (window drops end the open activity)
                                     ▼  EventSink
  Recorder (dtm-processing) ── validate → close previous activity → session (gap) → project match
                                     ▼  one transaction per event
  Database (dtm-storage) ── SQLite (WAL) + FTS5
                                     ▼
  Runtime queries (dtm-runtime) ── Tauri commands ── Timeline / Projects / Privacy / Settings
```

### Capture lifecycle

```
Stopped ──start──► Running ──pause──► Paused ──resume──► Running
   ▲                  │                  │
   └───────stop───────┴───────stop───────┘
```

- Never auto-starts. `stop()` joins the collector threads before recording
  `Stopped`, so nothing is recorded afterwards.
- Pause: threads block on a condition variable, the folder watcher is dropped,
  the gate drops in-flight events; the open activity/session end as `paused`.
- The app has no tray or background mode: closing the window exits the
  process and the `RunEvent::Exit` handler calls `Runtime::shutdown()`.
- After a crash, the next start closes the dangling activity at the last
  heartbeat (`interrupted`).
- One instance only (`tauri-plugin-single-instance`, registered first): a
  second launch focuses the existing window and exits before opening the
  database, so two recorders never share it.
- Deletion is refused while recording and runs in one transaction
  (`Runtime::delete_activity_range`, `Runtime::delete_all_activity`).

### Phase 2 flows

**Timeline and search.** Views call paged, filtered queries
(`query_activities` with a keyset cursor, `get_activity_buckets`,
`get_sessions`, `get_activity_detail`). Filtering, text matching (FTS5 prefix
query, LIKE fallback) and aggregation happen in SQLite/Rust; the frontend
never loads the whole database.

**Analytics.** `get_analytics(day_edges, filter)` takes the local midnights of
the chosen days (so days follow the user's time zone, including 23- and
25-hour days) and returns totals, per-day and per-hour time, applications,
projects, browser domains and a session-length histogram. One ordered pass
clips activities to the range and to each other (overlaps counted once);
open activities count until now and are reported separately; idle gaps are
reported, not counted as use; browser time per domain is labelled as an
estimate.

**Screenshots.** `take_screenshot` (Tauri) hides the window, waits briefly,
then `Runtime::take_screenshot` checks every visible window against the
privacy gate, captures the monitor, writes `screenshots/screenshot-<ms>-<n>.png`
(create-new) and inserts the row linked to the current session/activity; the
file is removed again if the insert fails. Images reach the WebView only as
bytes over IPC (`get_screenshot_image`, shown via a `blob:` URL).

**Browser.** Chrome starts the app's own executable as a native-messaging
host (`main` branches on the `chrome-extension://…/` argument before Tauri
starts). The host checks the extension origin, then forwards each message as
one JSON line over a per-user named pipe to the running app, which validates
it (`dtm_browser::validate_event`), applies the integration switch, the
recording state and the privacy gate, and stores it via the recorder. No
network port is opened.

```
Chrome extension ──native messaging (stdio)──► digital-time-machine.exe (host mode)
                                                   │ origin check, framing
                                                   ▼ named pipe (current user only, peer exe checked)
                                         running app ── validate ── gate ── recorder ── SQLite
```

## 3. Crates and responsibilities

All Rust crates live in one Cargo workspace (root `Cargo.toml`). Dependencies
flow **downward only**; `dtm-core` depends on no internal crate.

| Crate                  | Path                | Responsibility                                                                                                                             |
| ---------------------- | ------------------- | ------------------------------------------------------------------------------------------------------------------------------------------ |
| `dtm-core`             | `crates/core`       | Event contract (`ActivityEvent`, schema v2), stored record types, `CoreError`/`ErrorCode`, `Timestamp`, validation, ids, subsystem status. |
| `dtm-platform`         | `crates/platform`   | `PlatformAdapter` (foreground window + process info, idle duration, process-exit watch). Win32 implementation; `unsupported` fallback.     |
| `dtm-privacy`          | `crates/privacy`    | Permanent `PRODUCT_RULES`, `PrivacySettings`, `PrivacyGate`, path normalization (`paths`).                                                 |
| `dtm-capture`          | `crates/capture`    | `CaptureEngine` lifecycle and threads, `WindowTracker`, folder-event translation/dedupe, read-only Git queries, `EventSink`.               |
| `dtm-processing`       | `crates/processing` | `Pipeline` (validation), `Sessionizer`, `ProjectMatcher`, `Recorder` (the `EventSink` that writes records).                                |
| `dtm-storage`          | `crates/storage`    | SQLite database, migrations, FTS5 check, corruption quarantine, typed queries, timeline read models and analytics.                         |
| `dtm-runtime`          | `crates/runtime`    | Composition root and service API used by IPC: opens the DB, builds recorder + engine, **validates every request**, folder rules, settings. |
| `dtm-search`           | `crates/search`     | `SearchQuery` model + validation (keyword search runs in `dtm-storage`; hybrid search in `dtm-runtime::ai`).                               |
| `dtm-browser`          | `crates/browser`    | Browser protocol (versioned JSON), message validation, URL sanitizing, native-messaging framing and the host loop.                         |
| `dtm-ai`               | `crates/ai`         | Loopback-only endpoint and HTTP client, Ollama client (`ModelBackend`), vectors, grounded prompts and answer verification.                 |
| `dtm-screenshot`       | `crates/screenshot` | `ScreenshotRequest` (only trigger: `UserAction`), capture through the adapter, PNG encoding.                                               |
| `digital-time-machine` | `src-tauri`         | Tauri shell: `AppState`, thin IPC commands, native folder picker, permissions, exit handling. No domain logic.                             |

### Why separate crates (not just modules)?

- The compiler enforces the dependency direction: `dtm-privacy` _cannot_
  accidentally call storage.
- Domain crates compile and test without Tauri or a WebView — fast `cargo
test`, and future reuse (e.g. a CLI or a native-messaging host for the
  browser extension).
- Each crate is small enough to review in one sitting.

## 4. Frontend

```
src/
├── main.tsx              entry; mounts <App/>
├── app/                  shell: App, Sidebar, StatusBar, view registry
├── views/                one component per top-level view
├── components/           small presentational primitives (Icon, ViewHeader, EmptyState)
├── contracts/            TypeScript mirrors of Rust contracts (events, commands)
├── lib/                  ipc (typed invoke), useCommand hook, date helpers
├── styles/               tokens.css (design tokens) + app.css
└── test/                 Vitest setup
```

- **No router library.** Five views are switched with local state. A router
  becomes worthwhile once deep links (e.g. "open this moment") exist.
- **No state library.** Server state comes from IPC via `useCommand`. Revisit
  when the timeline needs caching/pagination (likely a small custom store or
  TanStack Query).
- **No UI kit / CSS framework.** A ~400-line stylesheet driven by design tokens
  keeps the look deliberate and the bundle small.
- **Design language:** charcoal surfaces, 1px borders, white/grey type, a
  single muted blue accent; no gradients, glows or decorative cards.

## 5. IPC boundary

The IPC boundary is the main attack surface (the WebView renders data derived
from window titles, URLs and file names). Rules:

1. **Allow-list.** Commands are declared in `src-tauri/build.rs`
   (`AppManifest::commands`). Tauri generates an `allow-<command>`
   permission for each; `capabilities/default.json` grants them to the `main`
   window only. Unlisted commands are uncallable.
2. **Validate.** Every argument is validated with `dtm_core::validation` (or a
   domain parser like `SearchQuery::parse`) before use. Invalid input returns
   `invalid_input`, never panics.
3. **Typed errors.** Commands return `Result<T, CommandError>`, serialized as
   `{ code, message }`. `code` is a stable `ErrorCode`; messages never contain
   captured activity.
4. **Typed calls.** The frontend calls only through `call()` in
   `src/lib/ipc.ts`, typed by `CommandMap` in `src/contracts/commands.ts`.
5. **Strict CSP.** `script-src 'self'`, `style-src 'self'`, `connect-src` limited
   to IPC. `withGlobalTauri` is off and prototypes are frozen.

## 6. Shared contracts

`ActivityEvent` (Rust: `crates/core/src/event.rs`, TS:
`src/contracts/events.ts`) is the only shape activity takes anywhere in the
system:

```json
{
  "schema_version": 1,
  "id": "…",
  "occurred_at": 1765900000000,
  "source": "window",
  "payload": { "type": "app_focused", "data": { "app_id": "…", "app_name": "…" } }
}
```

- `source` is derived from `payload.type`; inconsistent events are rejected.
- `contracts/fixtures/activity_event.v1.json` is parsed by **both** test
  suites, so wire-format drift fails CI on whichever side changed.
- Breaking changes bump `EVENT_SCHEMA_VERSION`; storage keeps the version per
  row so old rows can be migrated or read by version.

## 7. Platform adapters

`dtm_platform::current()` returns the adapter for the compile target.

| Capability        | Windows implementation                                                                                          |
| ----------------- | --------------------------------------------------------------------------------------------------------------- |
| Foreground window | `GetForegroundWindow`, `GetWindowTextW`, `GetWindowThreadProcessId`                                             |
| Process info      | `OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION)`, `QueryFullProcessImageNameW`, `GetProcessTimes`, version info |
| UWP apps          | Child window of `ApplicationFrameHost` resolved via `EnumChildWindows`                                          |
| Idle time         | `GetLastInputInfo` (time of last input only — no input content)                                                 |
| Process exit      | `OpenProcess(SYNCHRONIZE)` + `WaitForSingleObject(…, 0)`                                                        |
| Display capture   | GDI `BitBlt` of the monitor under the app window, on user request only (`windows/capture.rs`)                   |
| Visible windows   | `EnumWindows` + `IsWindowVisible` / `IsIconic` / DWM cloaked check (privacy check before a screenshot)          |
| Browser pipe      | Named pipe, current-user DACL, remote clients rejected, peer executable checked (`windows/pipe.rs`)             |
| Chrome host entry | `HKCU\Software\Google\Chrome\NativeMessagingHosts\app.digitaltimemachine.browser` (`windows/registry.rs`)       |

Inaccessible processes (elevated, protected, already exited) degrade to the
information that is available; an empty title is recorded as empty.

**Polling, not hooks (Phase 1 decision).** The foreground window is sampled at
a configurable interval (default 1 s). Polling needs no message loop, has no
hook DLL, is trivially pausable, and its cost is a few syscalls per second.
Transitions are de-duplicated in `WindowTracker`, so only changes are
recorded. `SetWinEventHook` may be added later to reduce latency.

macOS (Accessibility + `CGWindowList`, ScreenCaptureKit) and Linux (X11 /
Wayland portals) will be added as sibling modules without changing the trait
consumers. File watching (`notify` crate) and Git (`git` CLI or `gix`) are
cross-platform and live in their collectors, not in the adapter.

The workspace denies `unsafe_code`; `crates/platform/src/windows.rs` opts in
with a scoped `#[allow(unsafe_code)]`, and every call is wrapped in a safe
function with owned handles.

## 8. Error handling

- Domain crates return `CoreResult<T>` (`Result<T, CoreError>`), defined with
  `thiserror`.
- `CoreError::code()` maps to a stable `ErrorCode` for the UI.
- `unwrap`/`expect` are linted (`clippy::unwrap_used`, `expect_used`) outside
  tests; the only `expect` in production code is Tauri startup failure.

## 9. Local AI (Phase 3)

Optional and **off by default**. Everything runs through
[Ollama](https://ollama.com) on this computer; there is no other AI path and
no online fallback.

```
Settings → Local AI (on)            ┌──────────────── dtm-runtime::ai ───────────────┐
        │                           │ indexer thread ──▶ semantic_docs ──▶ embeddings│
        ▼                           │      │ batches of 32 texts       (f32 vectors)│
  set_ai_settings ─────────────────▶│      ▼                                         │
                                    │  dtm-ai::OllamaClient ── HTTP ──▶ 127.0.0.1:11434
search_hybrid / summarize_activity  │      ▲                                         │
ask_memory ────────────────────────▶│ retrieve (FTS5 + vectors) → facts + records →  │
                                    │ model (JSON schema) → verify → GroundedReply   │
                                    └────────────────────────────────────────────────┘
```

**Connection.** `dtm_ai::Endpoint::parse` accepts only `http://` with a
loopback host (`127.0.0.1`, `::1`, `localhost`) and no path, query or
credentials; anything else is refused with `privacy_blocked`. The HTTP client
(`crates/ai/src/http.rs`, std only) connects to loopback addresses only and
never resolves a name through DNS (`localhost` maps to `127.0.0.1`/`::1`
directly). Timeouts: status 5 s, embeddings 180 s, chat 300 s (the first
request after Ollama starts loads the model from disk).

**Status and models.** `get_ai_status` reports whether Ollama is installed
(file checks only, nothing is run), running and which models it has.
Turning AI on picks installed models if the configured ones are missing
(an embedding model and a language model; defaults `nomic-embed-text` and
`llama3.2:3b`).

**Indexing (incremental).** `semantic_docs` holds one row per _distinct_
searchable text — "application: window title" or "page title (domain)" — so
10 000 activities in the same document are one text. A watermark
(`settings['ai.index.watermark']`) remembers the last activity and page
already turned into texts. A background thread (started only while AI is
on, stopped on shutdown or when AI is turned off) embeds pending texts
newest first, in batches of 32, waits 30 s when idle and 60 s after an
error. Vectors are L2-normalized `f32` stored in `embeddings` with the
model name; changing the embedding model removes other models' vectors.
**Rebuild** recomputes all.

**Hybrid search.** Keyword results come from FTS5 (any word, newest first,
up to 200). Semantic results compare the query vector with every stored
vector (cosine; vectors cached in memory and reloaded when their count or
last id changes): texts with similarity ≥ 0.45 and within 0.15 of the best
match, at most 40, each expanded to its 5 newest activities. Both lists are
merged by reciprocal-rank fusion (`1 / (60 + rank)`). Filters (dates,
application, project) apply to both. With AI off or Ollama unreachable the
search is keywords only and says so.

**Grounded summaries and answers.** The app, not the model, computes the
facts: period, measured active time (overlapping activities counted once,
idle excluded), activity and session counts, time per application and
project. It retrieves the records (activities grouped by application and
title, plus pages) and numbers them. The model must reply in a JSON shape
enforced by Ollama (`format`): `{found, answer}` or `{points: [...]}`, at
temperature 0. The app then verifies each statement
(`crates/ai/src/prompt.rs`):

- Its **sources** are the records whose title (else application) words it
  mentions — computed by the app, never taken from the model.
- A statement that matches no record and no computed number is marked
  **not in records**, and a warning is shown. Clock times that appear in no
  record are reported.
- `found: false`, an empty answer, or an answer that opens with a denial
  ("No", "You did not …") becomes the fixed sentence _"I can't find that in
  your recorded activity."_
- When retrieval finds nothing, the model is not called at all.
- When the model is unavailable, the facts and records are still returned,
  with the reason.

Window titles are passed as data and the prompt tells the model to ignore
instructions inside them; the verification step limits what a misled model
can claim. Conversation history (last 3 turns) is held by the UI only and
never stored.

**UI.** Settings → Local AI (status, model pickers, on/off, index progress,
rebuild); Search shows _Words_ / _Meaning_ matches; **Ask** (questions with
time phrases such as "yesterday" or "last week" read in the UI; otherwise
the last 30 days); **Summary** on the timeline for the shown day, week or
month and filters. Each statement links to its records, which open the
activity on the timeline. While the model works the UI shows the elapsed
time and a **Stop waiting** button.

## 10. Testing strategy

| Level            | Tooling                               | Scope                                                              |
| ---------------- | ------------------------------------- | ------------------------------------------------------------------ |
| Rust unit        | `cargo test --workspace`              | Each crate's logic (privacy gate, validation, …)                   |
| Contract         | Shared JSON fixtures                  | Rust ↔ TS wire compatibility                                       |
| Frontend unit/UI | Vitest + Testing Library (jsdom)      | Helpers, IPC wrapper, shell navigation                             |
| Integration      | In-memory / temp-file SQLite          | Recorder → store; runtime with fake adapter; restart persistence   |
| Windows          | `crates/platform/tests`               | Real Win32 calls (structural assertions only)                      |
| File watching    | `tempfile` folders + real `notify`    | Approved vs. unapproved folders, exclusions, pause                 |
| Installed app    | WebView2 DevTools protocol (scripted) | Installed build against a copy of the data (`DTM_DATA_DIR`)        |
| Chrome           | Chrome with a throwaway profile       | Unpacked extension + native host + installed app, end to end       |
| Local AI         | Fake `ModelBackend`; live Ollama test | Indexing, hybrid search, grounding rules; real model (`--ignored`) |

## 11. Key decisions (ADR summary)

| #   | Decision                                          | Rationale                                                                                                   |
| --- | ------------------------------------------------- | ----------------------------------------------------------------------------------------------------------- |
| 1   | Cargo workspace with domain crates                | Compiler-enforced boundaries; fast, Tauri-free tests.                                                       |
| 2   | Typed tables per kind (activities, files, Git)    | Immutable closed activities; simple, indexed timeline queries.                                              |
| 3   | Privacy enforced by types, then by a gate         | Forbidden data has no variant; configurable rules run before storage.                                       |
| 4   | Explicit command allow-list via `AppManifest`     | Least privilege at the IPC boundary.                                                                        |
| 5   | UTC milliseconds everywhere; local time in the UI | No timezone ambiguity in storage.                                                                           |
| 6   | Minimal dependencies                              | Smaller attack surface and maintenance burden.                                                              |
| 7   | TypeScript 6.0 (not 7.x)                          | `typescript-eslint` does not yet support TS 7.                                                              |
| 8   | Foreground polling (configurable) in Phase 1      | No hooks or message loop; easy pause; dedupe makes cost negligible.                                         |
| 9   | Native folder picker on the Rust side             | The WebView never supplies filesystem paths.                                                                |
| 10  | Capture lifetime = app lifetime                   | No hidden background recording after the window closes.                                                     |
| 11  | `dtm-runtime` service layer                       | Validation and composition testable without Tauri.                                                          |
| 12  | Git via the `git` CLI (hardened, read-only)       | No libgit2/gix dependency; works with the user's own Git.                                                   |
| 13  | In-app confirmations, not `window.confirm`        | In the WebView `confirm()` returned at once without blocking.                                               |
| 14  | Native messaging + named pipe, no HTTP port       | Only Chrome (for our pinned extension ID) can start the host; only the same executable can talk to the app. |
| 15  | Local days computed in the UI, sent as edges      | Storage stays UTC; the backend needs no time-zone database.                                                 |
| 16  | Charts in HTML/CSS, no chart library              | Accessible buttons, small bundle, consistent styling.                                                       |
| 17  | Ollama over a std-only loopback HTTP client       | No HTTP/TLS dependency; cannot reach a non-local host even if misconfigured.                                |
| 18  | Embed distinct texts, not activities              | Repeated windows cost nothing; deletion removes a text with its last activity.                              |
| 19  | App computes facts and sources; model only words  | Small local models mis-cite and miscount; verification keeps answers tied to stored records.                |
