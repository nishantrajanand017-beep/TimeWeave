//! Capture orchestration.
//!
//! [`CaptureEngine`] owns the capture lifecycle (stopped → running ⇄ paused
//! → stopped) and three collectors:
//!
//! * [`tracker`] — foreground application / window-title tracking, polled at
//!   a configurable interval and turned into *transitions* (no event is
//!   produced while nothing changes), plus idle detection and application
//!   start/close for focused processes.
//! * [`files`] — monitoring of user-approved folders (paths and change kinds
//!   only; file contents are never opened), with duplicate suppression.
//! * [`git`] — metadata of registered projects' repositories (branch, commit
//!   hash, time, summary) read through the `git` CLI.
//!
//! Every event passes through the [`PrivacyGate`](dtm_privacy::PrivacyGate)
//! before it reaches the [`EventSink`] (the recorder in `dtm-processing`).
//! Collectors stop doing work while capture is paused or stopped.

pub mod engine;
pub mod files;
pub mod git;
pub mod tracker;

use dtm_core::error::CoreResult;
use dtm_core::event::ActivityEvent;
use dtm_core::time::Timestamp;

pub use engine::{CaptureConfig, CaptureEngine, CaptureStatus, GitRepo};

/// Receives events that passed the privacy gate.
pub trait EventSink: Send + Sync {
    /// Persist / process one event.
    fn accept(&self, event: ActivityEvent) -> CoreResult<()>;

    /// A window event was dropped by the privacy gate at `at`. The sink must
    /// end whatever activity was in progress (without learning anything
    /// about the suppressed window).
    fn suppressed(&self, _at: Timestamp) -> CoreResult<()> {
        Ok(())
    }

    /// Called on every window poll while capture is running, so the sink can
    /// record that capture was alive (for crash recovery).
    fn heartbeat(&self, _at: Timestamp) -> CoreResult<()> {
        Ok(())
    }
}
