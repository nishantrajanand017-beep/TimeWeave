//! `dtm-core` — the dependency-free heart of Digital Time Machine.
//!
//! Every other crate depends on this one; this crate depends on no other
//! internal crate. It owns:
//!
//! * [`event`] — the versioned activity-event contract shared with the
//!   frontend (mirrored in `src/contracts/events.ts`).
//! * [`error`] — the common error type and its stable, serializable codes.
//! * [`time`] — the canonical timestamp representation (UTC milliseconds).
//! * [`validation`] — small, reusable input validators for native commands.
//! * [`status`] — subsystem status reporting used by the UI shell.
//! * [`records`] — read models of stored rows returned to the UI.
//! * [`id`] — process-unique event ids.

pub mod diag;
pub mod error;
pub mod event;
pub mod id;
pub mod records;
pub mod status;
pub mod time;
pub mod validation;

pub use error::{CoreError, ErrorCode};
pub use event::{ActivityEvent, EVENT_SCHEMA_VERSION, EventPayload, EventSource};
pub use time::Timestamp;
