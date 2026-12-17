//! Session grouping (pure logic).
//!
//! A session is a period of continuous use. Activity that resumes within
//! `gap` of the last observed activity continues the current session, so
//! switching applications or taking a short break does not create a new
//! session. A longer gap (idle, away, paused) closes the session at the last
//! moment of activity and the next activity opens a new one.

use std::time::Duration;

use dtm_core::time::Timestamp;

/// What to do with sessions before recording activity at some time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionDecision {
    /// Keep using the current session.
    Continue(i64),
    /// Close `previous` (if any) at `close_at`, then open a new session.
    StartNew { previous: Option<(i64, Timestamp)> },
}

#[derive(Debug, Clone, Copy)]
struct Open {
    id: i64,
    last_active: Timestamp,
}

/// Tracks the open session. Session ids are assigned by storage and handed
/// back through [`Sessionizer::opened`].
#[derive(Debug)]
pub struct Sessionizer {
    gap_ms: i64,
    open: Option<Open>,
}

impl Sessionizer {
    pub fn new(gap: Duration) -> Self {
        Self {
            gap_ms: i64::try_from(gap.as_millis()).unwrap_or(i64::MAX),
            open: None,
        }
    }

    pub fn set_gap(&mut self, gap: Duration) {
        self.gap_ms = i64::try_from(gap.as_millis()).unwrap_or(i64::MAX);
    }

    /// The open session id, if any.
    pub fn current(&self) -> Option<i64> {
        self.open.map(|o| o.id)
    }

    /// Decide how activity starting at `at` is grouped.
    pub fn on_activity(&mut self, at: Timestamp) -> SessionDecision {
        match self.open {
            Some(o) if at.millis_since(o.last_active) <= self.gap_ms => {
                self.touch(at);
                SessionDecision::Continue(o.id)
            }
            Some(o) => {
                self.open = None;
                SessionDecision::StartNew {
                    previous: Some((o.id, o.last_active)),
                }
            }
            None => SessionDecision::StartNew { previous: None },
        }
    }

    /// Register the id of a session just opened at `at`.
    pub fn opened(&mut self, id: i64, at: Timestamp) {
        self.open = Some(Open {
            id,
            last_active: at,
        });
    }

    /// Activity was observed at `at` (e.g. an activity ended then).
    pub fn touch(&mut self, at: Timestamp) {
        if let Some(o) = self.open.as_mut()
            && at > o.last_active
        {
            o.last_active = at;
        }
    }

    /// Close the open session (pause/stop). Returns `(id, end)`.
    pub fn close(&mut self, at: Timestamp) -> Option<(i64, Timestamp)> {
        self.touch(at);
        self.open.take().map(|o| (o.id, o.last_active))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MIN: i64 = 60_000;

    #[test]
    fn short_breaks_and_switches_stay_in_one_session() {
        let mut s = Sessionizer::new(Duration::from_mins(10));
        assert_eq!(
            s.on_activity(Timestamp(0)),
            SessionDecision::StartNew { previous: None }
        );
        s.opened(1, Timestamp(0));
        for t in [MIN, 2 * MIN, 9 * MIN, 18 * MIN] {
            assert_eq!(s.on_activity(Timestamp(t)), SessionDecision::Continue(1));
        }
    }

    #[test]
    fn long_gap_closes_at_last_activity() {
        let mut s = Sessionizer::new(Duration::from_mins(10));
        s.on_activity(Timestamp(0));
        s.opened(1, Timestamp(0));
        s.touch(Timestamp(5 * MIN)); // activity ended at 5 min (e.g. idle began)
        assert_eq!(
            s.on_activity(Timestamp(30 * MIN)),
            SessionDecision::StartNew {
                previous: Some((1, Timestamp(5 * MIN)))
            }
        );
        assert_eq!(s.current(), None);
    }

    #[test]
    fn close_returns_last_activity() {
        let mut s = Sessionizer::new(Duration::from_secs(60));
        s.opened(7, Timestamp(100));
        assert_eq!(s.close(Timestamp(500)), Some((7, Timestamp(500))));
        assert_eq!(s.close(Timestamp(900)), None);
    }

    #[test]
    fn touch_never_moves_backwards() {
        let mut s = Sessionizer::new(Duration::from_secs(60));
        s.opened(1, Timestamp(1_000));
        s.touch(Timestamp(500));
        assert_eq!(s.close(Timestamp(0)), Some((1, Timestamp(1_000))));
    }

    #[test]
    fn gap_is_configurable() {
        let mut s = Sessionizer::new(Duration::from_secs(60));
        s.opened(1, Timestamp(0));
        s.set_gap(Duration::from_secs(10));
        assert!(matches!(
            s.on_activity(Timestamp(30_000)),
            SessionDecision::StartNew { .. }
        ));
    }
}
