# Privacy

Digital Time Machine records personal activity. Privacy is the product's
first requirement, not a feature. The rules below are **permanent**: they apply
to every version and are not configurable.

## Permanent rules

| Rule                                                        | How it is enforced                                                                                                                                                                             |
| ----------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| All activity data stays on this computer.                   | No network code in capture, storage or processing. Data lives in `%APPDATA%\app.digitaltimemachine.desktop`. Git is run with prompts disabled and only local subcommands (`log`, `rev-parse`). |
| No cloud database / no cloud sync.                          | One local SQLite file.                                                                                                                                                                         |
| No external AI APIs.                                        | Local AI uses Ollama on this computer only. The endpoint must be loopback HTTP (else `privacy_blocked`); the client never resolves names via DNS and never falls back to a remote service.     |
| No automatic screenshots.                                   | `dtm_screenshot::Trigger` has a single variant, `UserAction`; the only caller is the **Take screenshot** button. No timer or background path captures the screen.                              |
| No keylogging, typed text, mouse tracking or input capture. | No keyboard/mouse hooks. Idle detection uses `GetLastInputInfo`, which returns only the _time_ of the last input — never which key, character or position.                                     |
| No clipboard monitoring.                                    | No clipboard API in any adapter or event.                                                                                                                                                      |
| No microphone, webcam, audio or video recording.            | No media APIs; none in the contract.                                                                                                                                                           |
| No silent collection.                                       | Capture never starts by itself. Its state is shown in the sidebar and status bar (polled from the engine). Closing the window stops capture.                                                   |
| No private-browsing monitoring.                             | Windows whose title marks them as private (`InPrivate`, `Incognito`, `Private Browsing`, `(Private)`) are always dropped by `PrivacyGate`; the open activity is ended as `excluded`.           |
| No file contents.                                           | The folder watcher receives paths and change kinds only; no file is ever opened. Git: only hash, time, branch and the first line of a commit message.                                          |
| No collection outside approved folders.                     | Default is _no_ folders. The gate drops file events outside approved roots and inside excluded folders. Drive roots, the user-profile root and system folders cannot be approved.              |
| User-controlled pause and exclusions.                       | Pause/resume/stop at any time; excluded applications, title keywords and folders. Pause stops observation (threads sleep, the folder watcher is dropped).                                      |

The same list is compiled into the app (`dtm_privacy::PRODUCT_RULES`) and shown
on the Privacy screen.

## What Phase 3 adds (Local AI)

Off by default; turned on in Settings → Local AI. Requires
[Ollama](https://ollama.com) installed separately with local models.

| Data                                                                                                        | When                                      | Where           |
| ----------------------------------------------------------------------------------------------------------- | ----------------------------------------- | --------------- |
| One "search text" per distinct application + window title and page title + domain (copies of stored values) | While Local AI is on (background indexer) | `semantic_docs` |
| A vector of numbers per search text, computed by the local embedding model                                  | While Local AI is on                      | `embeddings`    |
| Your questions and the conversation                                                                         | Never stored (kept in the window only)    | —               |

- What leaves the app: only to `127.0.0.1:11434` (Ollama on this computer):
  window/page titles to compute vectors, and — when you click **Summarize**
  or **Ask** — your question plus the matching records (time, duration,
  application, title). Verified in the installed app: its only network
  connections while using AI were to `127.0.0.1:11434`.
- Ollama itself is a separate program with its own settings; the app does
  not configure it. Its installer adds an "Ollama" shortcut to your Startup
  folder so it runs at sign-in; remove it there if you prefer to start
  Ollama yourself. The app works without Ollama (keyword search, timeline,
  analytics).
- Answers are not trusted blindly: the app computes totals itself, links
  each statement to the records it mentions, marks statements it cannot
  match, and replies _"I can't find that in your recorded activity."_ when
  the records do not answer the question.
- Turning AI off stops indexing at once. Deleting a range or all activity
  also deletes the search texts and vectors that described it, in the same
  transaction.

## What Phase 2 adds

| Data                                                                                      | When                                                                        | Where            |
| ----------------------------------------------------------------------------------------- | --------------------------------------------------------------------------- | ---------------- |
| A screenshot of one monitor                                                               | Only when you click **Take screenshot**                                     | `screenshots/`   |
| Chrome page address (no query string, fragment or credentials), domain, title, time, kind | Only when Browser activity is **on** in Settings, not paused, and recording | `browser_events` |

**Screenshots.** The app window hides during the capture. Before capturing,
every visible window (not only the one in front) is checked: if an excluded
application, a window whose title contains an excluded keyword, or a private
browsing window is on screen, no screenshot is taken and the message names
the application (never the title). If the windows cannot be listed, the
screenshot is refused. Files are PNGs in the app data folder, shown in the app
through IPC only, deleted individually or with date-range / delete-all.

**Browser activity.**

- Off by default. Turning it on registers the native-messaging host for this
  Windows user (`HKCU\Software\Google\Chrome\NativeMessagingHosts\app.digitaltimemachine.browser`)
  and opens the local pipe; turning it off removes both. Other programs'
  entries are never touched.
- The extension asks only for `tabs`, `nativeMessaging` and `storage`. No
  host permissions and no content scripts, so it cannot read page contents,
  form fields, passwords or keystrokes. `"incognito": "not_allowed"` keeps it
  out of incognito windows; it also drops any incognito tab it is told about,
  and the app rejects such events again.
- Only `http`/`https` pages are sent. The query string, `#fragment` and any
  `user:password@` are removed in the extension and again in the app.
- Messages are validated strictly (unknown fields rejected, 64 KiB limit,
  timestamps within 5 minutes). The host accepts only the pinned extension ID
  (`jnpbehfmlfiifkonefmkkfcoodhpedlm`); the pipe accepts only the app's own
  executable for the same Windows user; nothing listens on the network.
- Pause in the extension popup (stops sending) or in Settings (the app
  ignores events). Pages are recorded only while recording is running and pass
  the same privacy gate as windows (excluded keywords apply to titles and
  addresses; `chrome.exe` excluded = no pages).
- A connection Chrome already had open stays open after you turn the
  integration off, until Chrome closes it; the app answers "turned off" on it
  and stores nothing.

**Analytics** are computed on demand from the stored records; nothing new is
collected and no scores are invented.

## What Phase 1 records

| Data                                                                   | When                                                   | Where                       |
| ---------------------------------------------------------------------- | ------------------------------------------------------ | --------------------------- |
| Foreground application (exe name, path, display name) and window title | While recording, on focus or (debounced) title changes | `activities`                |
| Start/end of each activity, end reason, session                        | While recording                                        | `activities`                |
| Process exit of a previously focused application                       | While recording                                        | `app_events`                |
| File path + change kind (created/modified/deleted/renamed)             | While recording, approved folders only                 | `file_events`               |
| Git commit metadata and current branch                                 | Registered project folders only                        | `git_events`                |
| Your rules and settings                                                | When you change them                                   | `privacy_rules`, `settings` |

Titles are truncated to 512 characters. Nothing else is collected.

## Defence in depth

1. **Unrepresentable.** Forbidden data types have no place in the
   `ActivityEvent` contract or platform traits. Adding one requires changing
   this document, the contract and the fixtures — a visible, reviewable act.
2. **Gate before storage.** Every event passes `PrivacyGate::evaluate` before
   the recorder sees it. Dropped events are discarded in memory and never
   written. Excluded windows only end the current activity; their title and
   application are not stored.
3. **Paths chosen natively.** The WebView cannot send a filesystem path:
   folders are picked in the native OS dialog on the Rust side and validated
   (exists, not a drive root / user root / system folder / app data folder,
   no overlap). No filesystem, shell or dialog plugin permission is granted to
   the WebView.
4. **Least-privilege IPC.** Only allow-listed commands are callable; all input
   is validated in `dtm-runtime`; strict CSP.
5. **Secure deletion.** SQLite `secure_delete=ON`.

## Default exclusions

Seeded on first run (editable on the Privacy screen): common password managers
and the Windows credential/consent prompts. See
`crates/storage/migrations/0001_initial.sql`.

## Lifecycle

- Capture starts only when you press **Start recording**.
- There is no tray icon or background service. Closing the main window exits
  the application; the exit handler stops capture first, ending the open
  activity and session with reason `stopped`.
- If the process is killed, the next launch closes the open activity at the
  last heartbeat (written every ≤30 s) with reason `interrupted`.
- Uninstalling keeps your database unless you tick "Delete the application
  data" in the uninstaller (see DEVELOPMENT.md → Packaging).

- Only one copy runs at a time; launching it again focuses the open window.

## Deleting your data

**Settings → Delete recorded activity.** Deletion is permanent.

- **Delete a date range** (local days, inclusive). The app asks for
  confirmation inside the window first.
- **Delete all activity.** Enabled only after you type `DELETE ALL`; the
  backend checks the phrase again.
- Both are refused while recording (pause or stop first).

Each deletion runs in a single database transaction and removes, for the
range (or everything): activities, sessions left empty, application
start/close events, file events, Git events, browser events, screenshots
(rows and image files), embeddings, and the matching full-text index
entries. Delete all also removes the stored application names and paths.
Afterwards the write-ahead log is checkpointed and truncated, and
`secure_delete` zeroes freed pages, so deleted text does not stay in the
database files.

Kept: projects, privacy rules and capture settings (configuration, not
recorded activity). Upgrades never delete the database. To remove
everything including configuration, quit the app and delete the data folder.

Single screenshots can also be deleted from **Screenshots**.

Not yet available: automatic retention periods (Phase 4).

## Contributor checklist

Any change that touches capture, storage, AI or IPC must answer:

- [ ] Does this collect anything not listed in the event contract?
- [ ] Can it run without the user knowing (no visible state)?
- [ ] Does any data leave the machine?
- [ ] Is it subject to pause and exclusions?
- [ ] Will the new data be removed by "forget range" once it exists?
