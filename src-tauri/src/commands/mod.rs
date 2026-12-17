//! IPC commands exposed to the frontend.
//!
//! Rules for every command (see `ARCHITECTURE.md` → "IPC boundary"):
//!
//! 1. Register it in `build.rs` and grant it in `capabilities/default.json`.
//! 2. Validate every argument with `dtm_core::validation` before use.
//! 3. Return `CommandResult<T>`; never panic on bad input.
//! 4. Never return captured activity in an error message.
//! 5. Mirror request/response types in `src/contracts/commands.ts`.

// Tauri deserializes command arguments into owned values and injects `State` by
// value, so this pedantic lint does not apply to command signatures.
#![allow(clippy::needless_pass_by_value)]

pub mod activity;
pub mod ai;
pub mod browser;
pub mod capture;
pub mod data;
pub mod graph;
pub mod maintenance;
mod picker;
pub mod privacy;
pub mod projects;
pub mod screenshots;
pub mod search;
pub mod system;
pub mod timeline;

#[cfg(test)]
mod tests;
