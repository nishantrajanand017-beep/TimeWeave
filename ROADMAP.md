# Roadmap

Phases are delivered in order; each ends with a working, tested build.

## Phase 0 — Foundation ✅

- Tauri 2 + React + TypeScript + Vite project.
- Rust workspace with domain crates and one-way dependencies.
- Versioned activity-event contract shared by Rust and TypeScript.
- Restricted, validated IPC commands with typed errors.
- Desktop shell: Timeline (empty), Search, Projects, Privacy, Settings.
- Linting, formatting and tests for both languages. Documentation.

## Phase 1 — Capture and storage (Windows) ✅

- Windows adapter: foreground app, exe path, window title, process exit,
  idle time (polling, configurable interval).
- Capture engine: start / pause / resume / stop, explicit lifecycle; capture
  stops when the app exits; crash recovery via heartbeat.
- SQLite storage (bundled, FTS5 verified at startup) with migrations, schema v2
  (`0001_initial.sql` + FTS5 step), corruption quarantine.
- Recorder: activities, sessions (inactivity gap), application events.
- Opt-in folder monitoring (approved folders, exclusions, pause per folder).
- Projects with local Git metadata (commits, branch).
- Privacy UI: approved/excluded folders, excluded apps and title keywords.
- Timeline: real activity for a day (simple lane marks + activity list).
- NSIS and MSI installers.
- User-controlled deletion: date range and delete-all (transactional, FTS
  kept consistent, explicit confirmation).
- Single running instance.

## Phase 2 — Timeline, search, screenshots, browser, analytics ✅ (awaiting review)

- Timeline: day, week and month views; previous / next / Today; date picker;
  session-grouped activity list with idle and "no recording" gaps; one muted
  color per application; lanes for applications, browser pages, files, Git
  and screenshots.
- Activity details: application, title, start/end, duration, end reason,
  project, program path, session position; previous/next in session; linked
  browser pages, file changes and screenshots.
- Search and filters: keyword search over application names and window
  titles (FTS5, prefix match), filters for date range, application, project
  and session; paged backend queries (keyset pagination).
- Screenshots: only when you click **Take screenshot**; the app window hides
  for the capture; refused while an excluded or private window is visible;
  viewer, per-screenshot delete; included in range / delete-all deletion.
- Chrome extension (Manifest V3) with native messaging: off until enabled in
  Settings; pause/resume in the app and in the extension; URL, domain, title,
  time; navigation and tab activation; query strings, fragments and
  credentials stripped; incognito never recorded; duplicates ignored.
- Visual analytics: daily/weekly/monthly usage, applications, projects,
  websites (visits counted, time estimated), weekday × hour heatmap, session
  length distribution, comparison with the previous period, date ranges and
  filters; every chart opens the matching activity on the timeline.
- Schema v3 (additive migration).

Moved to Phase 4: automatic retention periods; event-driven foreground
tracking (`SetWinEventHook`).

## Phase 3 — Local intelligence (Ollama) ✅ (awaiting review)

- Ollama detection (installed / running / version / models) and status in
  Settings → Local AI; choice of embedding and language model; off by
  default; no remote fallback; loopback-only client.
- Local embeddings per distinct text in SQLite, computed incrementally in the
  background (batches of 32), rebuild option, removed with deleted activity.
- Hybrid search: FTS5 keywords + semantic similarity, fused; filters for
  dates, application and project; _Words_ / _Meaning_ labels.
- Grounded summaries for the timeline's day, week, month and filters
  (session, project, application); facts computed by the app.
- **Ask**: questions about your history, time phrases ("yesterday", "last
  week", "on Tuesday"), follow-ups, statements linked to their records,
  unsupported statements flagged, "not found" when the records do not
  answer, stop waiting.
- Schema v4 (additive migration).

## Phase 4 — Finalization and reliability

- Reliability: crash recovery, integrity checks, migrations, logging,
  shutdown, installer upgrade/uninstall.
- Measured performance work (capture CPU, memory, query and timeline times,
  large histories, embedding throughput).
- Settings completeness (storage location where supported), retention
  periods, UI polish, distribution docs.

## Later — Reconstruction and polish

- Performance work for large histories; export/backup.
- Signed installers, auto-update, onboarding.

## Later — Cross-platform

- macOS adapter (Accessibility API, ScreenCaptureKit).
- Linux adapter (X11; Wayland via portals where available).
