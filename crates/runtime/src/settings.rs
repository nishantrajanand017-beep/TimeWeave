//! User-tunable capture settings, persisted in the `settings` table.

use std::time::Duration;

use dtm_capture::CaptureConfig;
use dtm_core::error::{CoreError, CoreResult};
use dtm_core::validation;
use dtm_storage::Database;
use serde::{Deserialize, Serialize};

const KEY: &str = "capture.settings";

/// Settings exposed in the UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct CaptureSettings {
    /// Foreground-window sampling interval (250 ms – 10 s).
    pub poll_interval_ms: u64,
    /// Input inactivity that ends the current activity (30 s – 1 h).
    pub idle_threshold_secs: u64,
    /// Inactivity that starts a new session (1 – 240 min).
    pub session_gap_minutes: u64,
}

impl Default for CaptureSettings {
    fn default() -> Self {
        Self {
            poll_interval_ms: 1_000,
            idle_threshold_secs: 300,
            session_gap_minutes: 10,
        }
    }
}

fn check(field: &'static str, v: u64, min: i64, max: i64) -> CoreResult<()> {
    let v = i64::try_from(v).map_err(|_| CoreError::invalid(field, "out of range"))?;
    validation::in_range(field, v, min, max).map(|_| ())
}

impl CaptureSettings {
    pub fn validate(&self) -> CoreResult<()> {
        check("poll_interval_ms", self.poll_interval_ms, 250, 10_000)?;
        check("idle_threshold_secs", self.idle_threshold_secs, 30, 3_600)?;
        check("session_gap_minutes", self.session_gap_minutes, 1, 240)?;
        if self.session_gap_minutes * 60 < self.idle_threshold_secs {
            return Err(CoreError::invalid(
                "session_gap_minutes",
                "must be at least as long as the idle threshold",
            ));
        }
        Ok(())
    }

    /// Stored settings, or defaults if absent or invalid.
    pub fn load(db: &Database) -> CoreResult<Self> {
        Ok(db
            .setting_json(KEY)?
            .and_then(|v| serde_json::from_value::<Self>(v).ok())
            .filter(|s| s.validate().is_ok())
            .unwrap_or_default())
    }

    pub fn save(&self, db: &Database) -> CoreResult<()> {
        let value = serde_json::to_value(self)
            .map_err(|e| CoreError::Internal(format!("settings encode: {e}")))?;
        db.set_setting_json(KEY, &value)
    }

    pub fn session_gap(&self) -> Duration {
        Duration::from_secs(self.session_gap_minutes * 60)
    }

    pub fn capture_config(&self) -> CaptureConfig {
        CaptureConfig {
            poll_interval: Duration::from_millis(self.poll_interval_ms),
            idle_threshold: Duration::from_secs(self.idle_threshold_secs),
            ..CaptureConfig::default()
        }
    }
}
