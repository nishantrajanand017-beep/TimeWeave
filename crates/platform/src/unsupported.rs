//! Fallback adapter for operating systems without an implementation yet.
//! macOS and Linux adapters will replace this.

use std::time::Duration;

use dtm_core::error::{CoreError, CoreResult};

use crate::{ForegroundWindow, OsFamily, PlatformAdapter, ProcessWatch, RawImage};

#[derive(Debug, Default)]
pub struct UnsupportedAdapter;

impl UnsupportedAdapter {
    pub const fn new() -> Self {
        Self
    }
}

fn unsupported(feature: &'static str) -> CoreError {
    CoreError::UnsupportedPlatform {
        feature,
        platform: OsFamily::current().name(),
    }
}

impl PlatformAdapter for UnsupportedAdapter {
    fn os(&self) -> OsFamily {
        OsFamily::current()
    }

    fn foreground_window(&self) -> CoreResult<Option<ForegroundWindow>> {
        Err(unsupported("foreground window tracking"))
    }

    fn visible_windows(&self) -> CoreResult<Vec<ForegroundWindow>> {
        Err(unsupported("window listing"))
    }

    fn idle_duration(&self) -> CoreResult<Duration> {
        Err(unsupported("idle detection"))
    }

    fn watch_process(&self, _pid: u32) -> Option<Box<dyn ProcessWatch>> {
        None
    }

    fn capture_screen(&self, _point: Option<(i32, i32)>) -> CoreResult<RawImage> {
        Err(unsupported("screen capture"))
    }
}
