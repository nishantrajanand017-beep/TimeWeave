# Shared contracts

Cross-language contracts between the Rust backend and the TypeScript frontend.

- `fixtures/activity_event.v2.json` — canonical examples of every `ActivityEvent`
  payload in schema version 2. Both `crates/core` (Rust) and
  `src/contracts/events.test.ts` (TypeScript) parse this file, so a change to
  either side that breaks the wire format fails a test.

Fixture values are deliberately synthetic (`example.exe`, `C:/example/...`,
timestamps near the epoch). Never put real activity data here.
