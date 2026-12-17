//! Messages between the extension, the host and the app (JSON).

use serde::{Deserialize, Serialize};

/// Version of the message format. Messages with another `v` are refused.
pub const PROTOCOL_VERSION: u32 = 1;

/// Native-messaging host name registered with Chrome.
pub const HOST_NAME: &str = "app.digitaltimemachine.browser";

/// Id of the companion extension. Fixed by the public `key` in
/// `extension/chrome/manifest.json`, so it is the same on every machine.
pub const EXTENSION_ID: &str = "jnpbehfmlfiifkonefmkkfcoodhpedlm";

/// The only origin allowed to start the host.
pub fn extension_origin() -> String {
    format!("chrome-extension://{EXTENSION_ID}/")
}

/// Kind of browser event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EventKind {
    /// A page finished loading, or its title changed, in the active tab.
    Navigation,
    /// The user switched to another tab or browser window.
    Activation,
}

impl EventKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Navigation => "navigation",
            Self::Activation => "activation",
        }
    }
}

/// A browser event as sent by the extension (untrusted).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EventIn {
    pub v: u32,
    pub kind: EventKind,
    pub url: String,
    pub title: String,
    pub tab_id: i64,
    pub incognito: bool,
    /// When the browser observed it (UTC ms).
    pub ts: i64,
}

/// A message from the extension (untrusted).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Request {
    /// Ask for the integration status (popup).
    Status { v: u32 },
    /// Report an event.
    Event(EventIn),
}

/// What happened to a reported event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    Stored,
    /// Same page as the last stored event.
    Duplicate,
    /// The integration is turned off in the app.
    Disabled,
    /// Browser collection is paused in the app.
    Paused,
    /// Activity recording is not running in the app.
    NotRecording,
    /// Dropped by a privacy rule (private window, excluded title or app).
    Excluded,
    /// Not a page we record (e.g. `chrome://`), or malformed.
    Rejected,
}

/// State shown in the extension popup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatusInfo {
    pub enabled: bool,
    pub paused: bool,
    pub recording: bool,
}

/// Reply to every request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reply {
    pub ok: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<StatusInfo>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outcome: Option<Outcome>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<String>,
}

impl Reply {
    pub fn error(code: &str) -> Self {
        Self {
            ok: false,
            status: None,
            outcome: None,
            error: Some(code.to_owned()),
        }
    }
}
