# Development

## Prerequisites (Windows)

| Tool                        | Version used in Phase 0    | Notes                                   |
| --------------------------- | -------------------------- | --------------------------------------- |
| Node.js                     | 24.x (≥ 20.19 required)    |                                         |
| npm                         | 11.x                       |                                         |
| Rust                        | stable (≥ 1.91) via rustup | `x86_64-pc-windows-msvc` toolchain      |
| Git (optional)              | any 2.x                    | Only for project Git metadata           |
| Microsoft C++ Build Tools   | VS Build Tools 2026        | "Desktop development with C++" workload |
| WebView2 Runtime            | Evergreen                  | Preinstalled on Windows 11              |
| Ollama (optional, Phase 3+) | latest                     | Only needed for AI features             |

`rust-toolchain.toml` pins the stable channel with `rustfmt` and `clippy`.

## Setup

```powershell
npm install
```

## Everyday commands

| Command                               | What it does                                                     |
| ------------------------------------- | ---------------------------------------------------------------- |
| `npm run tauri dev`                   | Run the desktop app with hot reload                              |
| `npm run tauri build`                 | Build release installers (NSIS + MSI) in `target/release/bundle` |
| `npm run dev`                         | Frontend only, in a browser (no native backend)                  |
| `npm run check`                       | **Everything below, in order — run before committing**           |
| `npm run typecheck`                   | TypeScript strict type check                                     |
| `npm run lint`                        | ESLint (type-aware, strict)                                      |
| `npm run format` / `format:check`     | Prettier                                                         |
| `npm test`                            | Vitest (frontend + contract tests)                               |
| `npm run rust:fmt` / `rust:fmt:check` | rustfmt                                                          |
| `npm run rust:lint`                   | Clippy (pedantic, warnings are errors)                           |
| `npm run rust:test`                   | `cargo test --workspace`                                         |

Rust commands run from the repository root (the Cargo workspace root). Build
output goes to `./target`.

## Conventions

### Rust

- Domain logic goes in a `crates/*` crate, never in `src-tauri`.
- Dependencies only point "down" (see ARCHITECTURE.md §3). `dtm-core` has no
  internal dependencies.
- Return `CoreResult<T>`; no `unwrap`/`expect` outside tests.
- `unsafe` is denied workspace-wide; platform modules may opt in narrowly
  with a safety comment on every block.
- Add a dependency only with a reason (record it in the PR). Current external
  crates: `serde`, `serde_json`, `thiserror`, `tauri`, `tauri-build`.

### TypeScript / React

- Strict mode plus `noUncheckedIndexedAccess` and `exactOptionalPropertyTypes`.
- Call the backend only via `call()` in `src/lib/ipc.ts`.
- Keep contract types in `src/contracts/` in sync with Rust.
- Plain CSS with tokens from `src/styles/tokens.css`; no inline colours.

### Adding an IPC command

1. Implement it in `src-tauri/src/commands/<area>.rs`, returning `CommandResult<T>`.
2. Validate all arguments (`dtm_core::validation`).
3. Register it in `generate_handler!` (`src-tauri/src/lib.rs`).
4. Add its name to `COMMANDS` in `src-tauri/build.rs`.
5. Grant `allow-<command-name>` in `src-tauri/capabilities/default.json`.
6. Add it to `CommandMap` in `src/contracts/commands.ts`.
7. Add tests on both sides.

### Changing the event contract

1. Edit `crates/core/src/event.rs` and `src/contracts/events.ts` together.
2. Update `contracts/fixtures/activity_event.v1.json` (or add a `v2` file and
   bump `EVENT_SCHEMA_VERSION` for breaking changes).
3. Update PRIVACY.md if the change affects what is collected.

### Test data

Never commit real activity. Fixtures use obviously synthetic values
(`example.exe`, `Fixture …`, `C:/example/...`, epoch-adjacent timestamps).
Component tests replace the IPC layer with `src/test/fakeBackend.ts`, which
production code never imports; the real app only ever shows rows read from
the local database.

### Isolated data folder (`DTM_DATA_DIR`)

Set `DTM_DATA_DIR` to an **absolute** folder to run the app (dev or installed)
against a different data folder: database, screenshots and browser-host
manifest all go there. Relative paths are ignored. Use it to test against a
copy, never against your real `%APPDATA%\app.digitaltimemachine.desktop`:

```powershell
$env:DTM_DATA_DIR = "$env:TEMP\dtm-test"
& "$env:LOCALAPPDATA\Digital Time Machine\digital-time-machine.exe"
```

Note: turning Browser activity on in such an instance still writes the one
per-user Chrome registration (pointing at that instance's manifest); turning
it off removes it.

### Testing the installed app

WebView2 accepts DevTools arguments from the environment, which lets a script
drive the real installed UI and call commands through
`window.__TAURI_INTERNALS__.invoke`:

```powershell
$env:DTM_DATA_DIR = "$env:TEMP\dtm-test"
$env:WEBVIEW2_ADDITIONAL_BROWSER_ARGUMENTS = "--remote-debugging-port=9333"
& "$env:LOCALAPPDATA\Digital Time Machine\digital-time-machine.exe"
```

Then connect to `http://127.0.0.1:9333/json` with any CDP client. Do this only
with an isolated data folder.

### Chrome extension (development)

The extension lives in `extension/chrome/` and is also installed with the app
under `%LOCALAPPDATA%\Digital Time Machine\extension\chrome`. Its manifest
carries a public `key`, so the unpacked extension always has the ID
`jnpbehfmlfiifkonefmkkfcoodhpedlm`, which is the only origin the native host
accepts.

1. In the app: **Settings → Browser activity → Turn on** (registers the host).
2. In Chrome: `chrome://extensions` → **Developer mode** → **Load unpacked** →
   choose the `extension\chrome` folder shown in Settings.
3. Start recording in the app. The extension popup shows the connection
   state; pages appear on the timeline's browser lane.

`extension/chrome/core.js` holds the pure logic (filtering, URL stripping,
dedupe) and is tested by Vitest (`core.test.js`).

### Local AI (Ollama)

Install Ollama and the default models (about 2.3 GB):

```powershell
winget install --id Ollama.Ollama -e
ollama pull nomic-embed-text
ollama pull llama3.2:3b
```

Unit and integration tests use a fake `ModelBackend` and need no Ollama. A
live test against the real models is ignored by default:

```powershell
cargo test -p dtm-ai --test ollama_live -- --ignored --nocapture
```

It checks embedding similarity, a grounded summary and three questions
(including one the records cannot answer). The first run after Ollama starts
can take a minute or two while the models load; later calls take well under
a second on a GPU. If Ollama misbehaves, its log is at
`%LOCALAPPDATA%\Ollama\server.log`.

Prompts and answer verification live in `crates/ai/src/prompt.rs`. When you
change a prompt, run the live test a few times: small models are sensitive to
wording, and the app must stay grounded (sources computed by the app, unknown
statements flagged, "not found" when unsupported).

## Troubleshooting

- **`cargo` not found after installing rustup:** open a new terminal so
  `%USERPROFILE%\.cargo\bin` is on `PATH`.
- **Port 1420 in use:** Vite uses a fixed port (`strictPort`) because Tauri's
  `devUrl` points at it; stop the other process.
- **Blank window in dev:** check the WebView devtools (right-click → Inspect)
  for CSP errors.
- **`tauri build` fails while downloading NSIS/WiX:** see Packaging → Offline
  toolchain below.
- **Launching the app again does nothing visible:** only one copy runs
  (`tauri-plugin-single-instance`); the second launch focuses and restores the
  existing window and exits.
- **Closing the app from a script:** `Process.CloseMainWindow()` can pick
  Tauri's hidden helper window ("Tao Thread Event Target") instead of the
  real one, so nothing happens. Post `WM_CLOSE` to the window with class
  `Tauri Window` instead, or close it with the mouse.

## Packaging (Windows)

`npm run tauri build` produces both installers in `target/release/bundle/`:

| Installer | File                                            | Scope                              | Tested in Phase 1                                   |
| --------- | ----------------------------------------------- | ---------------------------------- | --------------------------------------------------- |
| NSIS      | `nsis/Digital Time Machine_<ver>_x64-setup.exe` | Per user (`currentUser`), no admin | Silent install, launch, reinstall, silent uninstall |
| MSI (WiX) | `msi/Digital Time Machine_<ver>_x64_en-US.msi`  | Per machine (needs admin/UAC)      | **Install not tested** (see below)                  |

Configuration lives in `src-tauri/tauri.conf.json` → `bundle.windows`.

NSIS was also tested as an upgrade (installing the new build over an
existing install): exit 0, exe replaced, database files byte-identical.

**MSI limitation.** The MSI is per-machine (`ALLUSERS=1`, summary word count
2 = elevation required). The development session that built it was not
elevated, and Windows asks for UAC consent before a per-machine install, so
the install, launch, upgrade and uninstall of the MSI were **not** tested.
What was checked without admin: the package opens, its properties
(ProductName, ProductVersion 0.1.0, UpgradeCode) are set, and an
administrative extract (`msiexec /a … /qn TARGETDIR=…`) exits 0 and contains
`PFiles\Digital Time Machine\digital-time-machine.exe` (version 0.1.0).
To test it, run from an elevated prompt:

```powershell
msiexec /i "target\release\bundle\msi\Digital Time Machine_0.1.0_x64_en-US.msi" /qn /l*v msi-install.log
msiexec /x "target\release\bundle\msi\Digital Time Machine_0.1.0_x64_en-US.msi" /qn /l*v msi-uninstall.log
```

### Toolchain (NSIS 3.11, WiX 3.14)

The Tauri bundler downloads NSIS and WiX from GitHub **once**, verifies their
hashes and caches them in `%LOCALAPPDATA%\tauri\NSIS` and
`%LOCALAPPDATA%\tauri\WixTools314`. Later builds reuse the cache and do not
download (verified: second build made no download). Nothing else is needed.

Offline toolchain: if GitHub is unreachable, copy those two folders from a
machine that has built once (same Tauri CLI version) into
`%LOCALAPPDATA%\tauri\`. The Phase 0 failure (`timeout: global`) was a
transient network timeout; the same URL downloads fine.

### What install / uninstall touch

| Location                                         | Contents                       | Install | Upgrade/reinstall | Uninstall (silent / default)                                   |
| ------------------------------------------------ | ------------------------------ | ------- | ----------------- | -------------------------------------------------------------- |
| `%LOCALAPPDATA%\Digital Time Machine\`           | exe, `uninstall.exe`           | created | replaced          | removed                                                        |
| Start menu shortcut, HKCU uninstall entry        |                                | created | kept              | removed                                                        |
| `%APPDATA%\app.digitaltimemachine.desktop\`      | `timeline.sqlite3` (your data) | —       | **kept**          | kept (removed only if "Delete the application data" is ticked) |
| `%LOCALAPPDATA%\app.digitaltimemachine.desktop\` | WebView2 cache                 | —       | kept              | kept (same option)                                             |

Silent commands used for testing:

```powershell
& ".\target\release\bundle\nsis\Digital Time Machine_0.1.0_x64-setup.exe" /S
& "$env:LOCALAPPDATA\Digital Time Machine\uninstall.exe" /S
```

Installers are unsigned; Windows SmartScreen may warn. Signing is planned
for a later phase.

Phase 2 additions to the install: `extension\chrome\*` (6 files) next to the
exe. When Browser activity is on, the app also writes
`<data>\browser\app.digitaltimemachine.browser.json` and the HKCU Chrome
registration above; turning it off removes both. The NSIS uninstaller
removes that one registry key (`src-tauri/windows/hooks.nsh`) and leaves other
programs' entries alone. The MSI has no such hook: turn Browser activity off
before uninstalling the MSI, or delete the key
`HKCU\Software\Google\Chrome\NativeMessagingHosts\app.digitaltimemachine.browser`.

### Live capture check

`crates/runtime/tests/windows_live.rs` exercises the real Win32 adapter,
engine and database with real windows (it opens small "DTM live check"
windows), so it is ignored by default:

```powershell
cargo test -p dtm-runtime --test windows_live -- --ignored --nocapture
```
