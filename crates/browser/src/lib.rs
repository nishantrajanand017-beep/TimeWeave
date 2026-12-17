//! Browser integration (Chrome, Manifest V3).
//!
//! ```text
//! Chrome extension ──native messaging (stdio)──► host process ──named pipe──► app
//!   (tabs events)      Chrome starts the host        (same .exe,       (validates,
//!                      only for the allowed          host mode)        privacy gate,
//!                      extension id                                    stores)
//! ```
//!
//! * No network listener exists. Chrome starts the host only for the
//!   extension id listed in the host manifest (`allowed_origins`).
//! * The host is the app's own executable started in host mode; it checks the
//!   calling origin and forwards each message over a named pipe that only
//!   the current user can open and that only accepts the app's own
//!   executable as a peer (checked on both ends).
//! * The app re-validates every message ([`validate`]): `http`/`https` only,
//!   query strings, fragments and credentials are stripped, incognito is
//!   refused, lengths and timestamps are bounded.

pub mod native;
pub mod protocol;
pub mod url;
pub mod validate;

pub use protocol::{
    EXTENSION_ID, HOST_NAME, Outcome, PROTOCOL_VERSION, Reply, Request, StatusInfo,
    extension_origin,
};
pub use validate::{ValidEvent, validate_event};
