//! Browser integration state and message handling.
//!
//! The integration is off until the user turns it on. While on, messages
//! from the native-messaging host (see `dtm_browser`) are validated and, if
//! recording is running and no privacy rule objects, stored.

use dtm_browser::protocol::EventIn;
use dtm_browser::{Outcome, Reply, Request, StatusInfo, validate_event};
use dtm_core::error::CoreResult;
use dtm_core::event::{CaptureState, EventPayload};
use dtm_core::time::Timestamp;
use dtm_privacy::{Decision, DropReason};
use dtm_processing::BrowserVisit;
use serde::{Deserialize, Serialize};

use crate::{Runtime, lock};

const SETTINGS_KEY: &str = "browser.integration";

/// Stored integration switches.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct BrowserSettings {
    pub enabled: bool,
    pub paused: bool,
}

/// Integration status for the Settings screen.
#[allow(
    clippy::struct_excessive_bools,
    reason = "independent yes/no facts shown to the user"
)]
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BrowserStatus {
    pub enabled: bool,
    pub paused: bool,
    pub recording: bool,
    pub extension_id: &'static str,
    pub host_name: &'static str,
    pub last_event_at: Option<Timestamp>,
    /// When the extension last talked to the app (this run only).
    pub last_contact_at: Option<Timestamp>,
    /// Set by the desktop layer: whether Chrome can find the host.
    pub host_registered: bool,
    /// Set by the desktop layer: the unpacked extension shipped with the app.
    pub extension_folder: Option<String>,
}

pub(crate) fn load_settings(db: &dtm_storage::Database) -> CoreResult<BrowserSettings> {
    Ok(db
        .setting_json(SETTINGS_KEY)?
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default())
}

impl Runtime {
    pub fn browser_settings(&self) -> BrowserSettings {
        *lock(&self.browser)
    }

    fn save_browser(&self, s: BrowserSettings) -> CoreResult<BrowserSettings> {
        let value = serde_json::to_value(s)
            .map_err(|e| dtm_core::error::CoreError::Internal(e.to_string()))?;
        lock(&self.db).set_setting_json(SETTINGS_KEY, &value)?;
        *lock(&self.browser) = s;
        Ok(s)
    }

    /// Turn the integration on or off. Turning it off also clears the pause.
    pub fn set_browser_enabled(&self, enabled: bool) -> CoreResult<BrowserSettings> {
        dtm_core::diag::info(
            "browser",
            if enabled {
                "integration turned on"
            } else {
                "integration turned off"
            },
            &[],
        );
        self.save_browser(BrowserSettings {
            enabled,
            paused: enabled && self.browser_settings().paused,
        })
    }

    pub fn set_browser_paused(&self, paused: bool) -> CoreResult<BrowserSettings> {
        let s = self.browser_settings();
        self.save_browser(BrowserSettings { paused, ..s })
    }

    pub fn browser_status(
        &self,
        host_registered: bool,
        extension_folder: Option<String>,
    ) -> CoreResult<BrowserStatus> {
        let s = self.browser_settings();
        Ok(BrowserStatus {
            enabled: s.enabled,
            paused: s.paused,
            recording: self.engine.state() == CaptureState::Running,
            extension_id: dtm_browser::EXTENSION_ID,
            host_name: dtm_browser::HOST_NAME,
            last_event_at: lock(&self.db).last_browser_event_at()?,
            last_contact_at: *lock(&self.browser_contact),
            host_registered,
            extension_folder,
        })
    }

    fn status_info(&self) -> StatusInfo {
        let s = self.browser_settings();
        StatusInfo {
            enabled: s.enabled,
            paused: s.paused,
            recording: self.engine.state() == CaptureState::Running,
        }
    }

    fn record_browser_event(&self, e: &EventIn, now: Timestamp) -> Outcome {
        let s = self.browser_settings();
        if !s.enabled {
            return Outcome::Disabled;
        }
        if s.paused {
            return Outcome::Paused;
        }
        if self.engine.state() != CaptureState::Running {
            return Outcome::NotRecording;
        }
        let v = match validate_event(e, now) {
            Ok(v) => v,
            Err(outcome) => return outcome,
        };
        match self.engine.privacy_decision(EventPayload::BrowserVisit {
            url: v.url.clone(),
            title: v.title.clone(),
        }) {
            Decision::Allow => {}
            Decision::Drop(DropReason::Paused) => return Outcome::NotRecording,
            Decision::Drop(_) => return Outcome::Excluded,
        }
        match self.recorder.record_browser(&BrowserVisit {
            occurred_at: v.occurred_at,
            kind: v.kind.as_str(),
            url: &v.url,
            domain: &v.domain,
            title: &v.title,
        }) {
            Ok(Some(_)) => Outcome::Stored,
            Ok(None) => Outcome::Duplicate,
            Err(_) => Outcome::Rejected,
        }
    }

    /// Handle one JSON line from the native-messaging host; returns one
    /// JSON line. Never panics on bad input.
    pub fn handle_browser_message(&self, line: &str) -> String {
        let now = Timestamp::now();
        *lock(&self.browser_contact) = Some(now);
        let reply = match serde_json::from_str::<Request>(line) {
            Ok(Request::Status { v }) if v == dtm_browser::PROTOCOL_VERSION => Reply {
                ok: true,
                status: Some(self.status_info()),
                outcome: None,
                error: None,
            },
            Ok(Request::Status { .. }) => Reply::error("unsupported_version"),
            Ok(Request::Event(e)) => {
                let outcome = self.record_browser_event(&e, now);
                Reply {
                    ok: true,
                    status: Some(self.status_info()),
                    outcome: Some(outcome),
                    error: None,
                }
            }
            Err(_) => Reply::error("invalid_message"),
        };
        serde_json::to_string(&reply)
            .unwrap_or_else(|_| r#"{"ok":false,"error":"internal"}"#.to_owned())
    }
}
