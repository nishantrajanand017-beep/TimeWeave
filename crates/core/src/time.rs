//! Canonical time representation.
//!
//! All persisted and transmitted timestamps are UTC milliseconds since the
//! Unix epoch. Local-time rendering is the frontend's responsibility.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// UTC milliseconds since the Unix epoch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Timestamp(pub i64);

impl Timestamp {
    /// The current wall-clock time. Falls back to the epoch if the system
    /// clock is set before 1970, which is treated as a clock fault upstream.
    pub fn now() -> Self {
        let millis = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_or(0, |d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX));
        Self(millis)
    }

    pub const fn as_millis(self) -> i64 {
        self.0
    }

    /// This timestamp moved back by `d` (saturating).
    #[must_use]
    pub fn minus(self, d: Duration) -> Self {
        Self(
            self.0
                .saturating_sub(i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
        )
    }

    /// This timestamp moved forward by `d` (saturating).
    #[must_use]
    pub fn plus(self, d: Duration) -> Self {
        Self(
            self.0
                .saturating_add(i64::try_from(d.as_millis()).unwrap_or(i64::MAX)),
        )
    }

    /// Milliseconds from `earlier` to `self` (negative if `earlier` is later).
    pub const fn millis_since(self, earlier: Self) -> i64 {
        self.0.saturating_sub(earlier.0)
    }

    /// Convert Unix seconds (e.g. from Git) to a timestamp.
    pub const fn from_unix_seconds(secs: i64) -> Self {
        Self(secs.saturating_mul(1000))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn now_is_after_2020() {
        // 2020-01-01T00:00:00Z
        assert!(Timestamp::now().as_millis() > 1_577_836_800_000);
    }

    #[test]
    fn arithmetic() {
        let t = Timestamp(10_000);
        assert_eq!(t.minus(Duration::from_secs(3)), Timestamp(7_000));
        assert_eq!(t.plus(Duration::from_millis(5)), Timestamp(10_005));
        assert_eq!(Timestamp(5).millis_since(Timestamp(8)), -3);
        assert_eq!(Timestamp::from_unix_seconds(2), Timestamp(2_000));
        assert_eq!(
            Timestamp(i64::MIN + 1).minus(Duration::from_secs(1)),
            Timestamp(i64::MIN)
        );
    }
}
