# Database

> **Status:** implemented in Phase 1 (`crates/storage`). The authoritative
> schema is [`crates/storage/migrations/0001_initial.sql`](crates/storage/migrations/0001_initial.sql);
> this document explains it.

## Engine and location

- **SQLite 3** via `rusqlite` with the **bundled** SQLite build, so FTS5 is
  compiled in on every machine. Availability is still **checked at startup**
  (`PRAGMA compile_options` → `ENABLE_FTS5`) and recorded in
  `settings['storage.fts5']`; without it the app runs with no full-text
  index rather than failing.
- Single file `timeline.sqlite3` in the per-user app-data folder
  (Windows: `%APPDATA%\app.digitaltimemachine.desktop\`), resolved through
  Tauri's path API. Never in the install folder, never synced.
- Pragmas on every connection: `foreign_keys=ON`, `busy_timeout=5000`,
  `journal_mode=WAL` (file databases), `synchronous=NORMAL`,
  `secure_delete=ON`.
- One connection, owned by `dtm-runtime` behind a mutex. All multi-row writes
  run in a transaction.

## Conventions

- Timestamps: `INTEGER` UTC milliseconds since the Unix epoch (`Timestamp`).
- IDs: `INTEGER PRIMARY KEY`.
- All tables are `STRICT`.
- All queries use bound parameters (`?1`, …); no SQL is built from input.
- Paths and app names are matched through normalized `*_key` columns
  (lower-case, forward slashes) so `C:\Work` and `c:/work/` are the same.

## Migrations

`crates/storage/src/migrate.rs` holds an ordered list of steps; the schema
version is `PRAGMA user_version`.

| Version | Step                                                                                                                                                                                                                 |
| ------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| 1       | `0001_initial.sql` — all tables, indexes, triggers, default rules                                                                                                                                                    |
| 2       | FTS5 check; create `activity_fts` if available                                                                                                                                                                       |
| 3       | `0003_phase2.sql` — additive: `browser_events` gains `kind`, `domain`, `browser`, `activity_id`; `screenshots` gains `activity_id`; indexes `browser_events_activity`, `screenshots_time`, `activities_session_time` |
| 4       | `0004_ai.sql` — additive: table `semantic_docs`; indexes `semantic_docs_app_title`, `semantic_docs_page`, `activities_app_title`, `browser_events_domain_title`                                                      |

Each step runs in its own transaction together with the `user_version`
update, so a failed migration leaves the previous version intact. A database
with a **newer** version than the app knows is refused (never downgraded).

### Missing or corrupt database

- Missing: created and migrated.
- Unreadable or failing `PRAGMA quick_check`: the file (and its `-wal`/`-shm`)
  is **renamed** to `timeline.sqlite3.corrupt-<unix-ms>` — never deleted —
  and a new database is created. Settings shows the quarantined path.

## Tables

| Table            | Purpose                                                                                                                                            | Duplicate protection                                                    |
| ---------------- | -------------------------------------------------------------------------------------------------------------------------------------------------- | ----------------------------------------------------------------------- |
| `applications`   | One row per executable (`app_key` = lower-cased exe name), display name, last known path, first seen.                                              | `UNIQUE(app_key)`                                                       |
| `sessions`       | Periods of continuous use. Closed once (`end_reason`: `inactive`, `paused`, `stopped`, `interrupted`).                                             | trigger `sessions_close_once`                                           |
| `activities`     | One foreground window of one application: title, `started_at`, `ended_at` (NULL while open), `end_reason`, session, optional project.              | `UNIQUE(application_id, started_at, title)`                             |
| `app_events`     | Process start/close observations for focused applications.                                                                                         | `UNIQUE(application_id, kind, occurred_at)`                             |
| `projects`       | Name, root folder, optional Git path, created time.                                                                                                | `UNIQUE(root_key)`                                                      |
| `file_events`    | Path, change kind, previous path (renames), project, session. **Never contents.**                                                                  | `UNIQUE(path, change, occurred_at)`                                     |
| `git_events`     | `commit` (hash, time, branch, first message line) or `branch_changed`. Deleted with the project.                                                   | `UNIQUE(project_id, commit_hash)`; identical consecutive branch ignored |
| `privacy_rules`  | `watch_folder`, `exclude_folder`, `exclude_app`, `exclude_title`; `enabled` flag (pause a folder).                                                 | `UNIQUE(kind, value_key)`                                               |
| `settings`       | Key → JSON value (`capture.settings`, `capture.heartbeat`, `storage.fts5`).                                                                        | primary key                                                             |
| `browser_events` | Chrome pages: time, `kind` (`navigation`/`activation`), sanitized URL, domain, title, browser, session, activity. Only when the integration is on. | consecutive identical URL + title ignored                               |
| `screenshots`    | User-requested screenshots: time, file name (in `screenshots/`), size, session, activity.                                                          | `UNIQUE(file_name)`                                                     |
| `semantic_docs`  | (v4) One row per distinct searchable text: `activity` (application + title) or `page` (title + domain). Removed with the last record it describes. | `UNIQUE(doc_key)`                                                       |
| `embeddings`     | Local vectors (`owner_kind = 'doc'`, `owner_id` → `semantic_docs`), model name, dimensions, little-endian `f32` blob. Only while Local AI is on.   | one per (owner, model)                                                  |
| `activity_fts`   | FTS5 index (`text`, `kind`, `ref_id`) over activity titles, app names and Git summaries. Populated now; queried in Phase 2.                        | —                                                                       |

Foreign keys: activities → sessions (`CASCADE`), → applications
(`RESTRICT`), → projects (`SET NULL`); file events → projects/sessions
(`SET NULL`); git events → projects (`CASCADE`).

Browser events and screenshots reference activities with `SET NULL`.

Indexes cover every query path: activities by time, by (application, time),
by (project, time) and by session; file events by time and (project, time);
Git events by (project, observed time) and commit time; sessions by start.

## Immutability

Activities are history. The `activities_immutable` trigger aborts any update
that changes the id, session, application, title or start time, sets a
different project, or changes the end of an **already closed** activity. The
only permitted updates are closing an open activity once and clearing a
project link when that project is deleted. Explicit user correction or
deletion is the only other way history changes.

## Deletion

`Database::delete_range(start, end)` and `Database::delete_all_activity()`
(`crates/storage/src/deletion.rs`) each run in **one transaction**: activity
rows, emptied sessions, app/file/Git/browser events, screenshot rows,
`semantic_docs` no longer describing any remaining record, their
embeddings, and the `activity_fts` entries (`kind` + `ref_id`) are removed
together or not at all. Git events use their commit time (or observation
time). Delete-all also clears `applications` and the capture heartbeat; it
keeps `projects`, `privacy_rules` and `settings`. After commit,
`PRAGMA wal_checkpoint(TRUNCATE)` empties the WAL; `secure_delete=ON`
zeroes freed pages (a test asserts the deleted text is gone from the file).
The runtime then removes screenshot image files named by the deleted rows
(plain file names inside `screenshots/` only).

The database is never deleted automatically, including during upgrades or
reinstall (verified with the NSIS installer).

## Crash recovery

The recorder writes `settings['capture.heartbeat']` at most every 30 s while a
session is open. On the next start, `close_dangling` closes any open activity
and session at the last heartbeat (never in the future, never before its
start) with reason `interrupted`.

## Retrieval

- Activities overlapping a time range, optionally filtered by application
  and/or project (`activities_in_range`), and most-recent N.
- Sessions in a range; applications; file events by range and project; Git
  events by project.
- Ranges are limited to 92 days and pages to 5 000 rows at the IPC boundary.
- Timeline (Phase 2): `query_activities` (filters: range, application,
  project, session, text; keyset cursor on `(started_at, id)`, pages of at
  most 1 000), `activity_buckets` (≤ 1 000 buckets), `session_summaries`,
  `activity_detail` (with neighbours in the session, linked pages, file
  changes and screenshots), browser events and screenshots by time.
- Text search uses the FTS5 index (`"term"*` per word, at most 8 words, input
  reduced to letters and digits so it cannot inject FTS syntax); without FTS5
  it falls back to `LIKE` with escaping.
- Analytics: `analytics(day_edges, filter)` over at most 366 local days —
  see ARCHITECTURE.md → Phase 2 flows.
- Local AI (v4, `crates/storage/src/semantic.rs`): `sync_semantic_docs`
  (incremental, watermark `settings['ai.index.watermark']`),
  `pending_semantic_docs(model, n)`, `store_embeddings` (writes only if the
  text is unchanged), `load_embeddings`, `semantic_doc_activities` (the
  activities a text describes, with the timeline filters). Indexes
  `activities(application_id, title)` and `browser_events(domain, title)`
  make the lookups cheap.
