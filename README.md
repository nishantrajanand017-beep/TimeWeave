# Digital Time Machine

A private, local-first desktop application that records the computer activity
you permit, stores it on your machine, and lets you search and revisit it on a
timeline.

> **Status: Phase 3 — local AI (Windows).** When you press _Start
> recording_, the app records which application and window are in the
> foreground, file changes in folders you approve, Git metadata of projects
> you register and — if you turn it on — the pages you open in Chrome, all in
> a local SQLite database. Browse it on a day/week/month timeline, search and
> filter it, take screenshots on request and see where your time went in
> Analytics. With [Ollama](https://ollama.com) installed, you can turn on
> Local AI to search by meaning, summarize a day or week and ask questions
> about your history — answered on this computer, with links to the records
> behind each statement. See [ROADMAP.md](ROADMAP.md).

## Principles

- **Local only.** No cloud database, no external AI APIs. Local AI runs through
  [Ollama](https://ollama.com) on `localhost`.
- **Explicit consent.** No keylogging, clipboard monitoring, audio, webcam or
  automatic screenshots. File tracking only in folders you choose.
- **User in control.** Pause and exclusion settings at all times.

Full rules: [PRIVACY.md](PRIVACY.md).

## Stack

| Layer    | Technology                                       |
| -------- | ------------------------------------------------ |
| Desktop  | Tauri 2, Rust (stable)                           |
| Frontend | React 19, TypeScript (strict), Vite              |
| Storage  | SQLite + FTS5 (bundled via `rusqlite`)           |
| Local AI | Ollama — embeddings + language models (optional) |

Windows is supported first; macOS and Linux are planned via platform adapters.

## Quick start

Prerequisites: Node.js ≥ 20.19, Rust stable (MSVC toolchain on Windows),
Microsoft C++ Build Tools and WebView2 (preinstalled on Windows 11).

```powershell
npm install
npm run tauri dev
```

Build the installers (NSIS `.exe` and `.msi`):

```powershell
npm run tauri build
```

More in [DEVELOPMENT.md](DEVELOPMENT.md).

## Documentation

| Document                           | Contents                                  |
| ---------------------------------- | ----------------------------------------- |
| [ARCHITECTURE.md](ARCHITECTURE.md) | Modules, data flow, boundaries, decisions |
| [DATABASE.md](DATABASE.md)         | SQLite schema, migrations and policies    |
| [PRIVACY.md](PRIVACY.md)           | Permanent privacy rules and enforcement   |
| [DEVELOPMENT.md](DEVELOPMENT.md)   | Setup, commands, conventions              |
| [ROADMAP.md](ROADMAP.md)           | Phased delivery plan                      |

## Repository layout

```
.
├── src/                 React + TypeScript frontend
├── src-tauri/           Tauri application shell (commands, state, config)
├── crates/              Rust domain crates (core, platform, privacy, capture, …)
├── contracts/           Cross-language contract fixtures
└── *.md                 Documentation
```
