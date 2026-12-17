//! Foreground-window transition tracking (pure logic, no OS calls).
//!
//! The poller feeds one [`Observation`] per poll; the tracker emits events
//! only for *meaningful transitions*:
//!
//! * a different application/process comes to the foreground → `AppFocused`
//!   (preceded by `AppStarted` if the process was created after capture began);
//! * the title changes within the same process and stays stable for
//!   `title_debounce` → `WindowTitleChanged` (timestamped when it first appeared);
//! * input idleness crosses `idle_threshold` → `IdleStateChanged{idle:true}`
//!   (timestamped when input stopped), and back → `IdleStateChanged{idle:false}`.
//!
//! Identical consecutive observations produce nothing.

use std::collections::HashSet;
use std::time::Duration;

use dtm_core::event::EventPayload;
use dtm_core::time::Timestamp;
use dtm_platform::ForegroundWindow;

/// Maximum title length kept (characters).
pub const MAX_TITLE_CHARS: usize = 512;

/// One poll result.
#[derive(Debug, Clone)]
pub struct Observation {
    pub at: Timestamp,
    pub window: Option<ForegroundWindow>,
    pub idle_for: Duration,
}

#[derive(Debug, Clone, Copy)]
pub struct TrackerConfig {
    pub idle_threshold: Duration,
    pub title_debounce: Duration,
}

#[derive(Debug, Clone)]
struct Current {
    pid: u32,
    app_id: String,
    title: String,
    pending_title: Option<(String, Timestamp)>,
}

/// Turns observations into transition events.
#[derive(Debug)]
pub struct WindowTracker {
    config: TrackerConfig,
    capture_started: Timestamp,
    current: Option<Current>,
    idle: bool,
    seen_pids: HashSet<u32>,
}

/// Events produced by one observation, in order.
pub type Transitions = Vec<(Timestamp, EventPayload)>;

/// Clean a window title: strip control characters, collapse whitespace, cap length.
pub fn clean_title(raw: &str) -> String {
    let collapsed = raw
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect::<String>()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    collapsed.chars().take(MAX_TITLE_CHARS).collect()
}

fn millis(d: Duration) -> i64 {
    i64::try_from(d.as_millis()).unwrap_or(i64::MAX)
}

impl WindowTracker {
    pub fn new(config: TrackerConfig, capture_started: Timestamp) -> Self {
        Self {
            config,
            capture_started,
            current: None,
            idle: false,
            seen_pids: HashSet::new(),
        }
    }

    pub fn set_config(&mut self, config: TrackerConfig) {
        self.config = config;
    }

    /// Forget the current window (after pause/resume) so the next
    /// observation is reported as a fresh focus.
    pub fn reset(&mut self, capture_started: Timestamp) {
        self.current = None;
        self.idle = false;
        self.capture_started = capture_started;
    }

    /// Feed one observation. Returns the transitions plus the pid of a
    /// newly seen process (to watch for exit).
    pub fn observe(&mut self, obs: Observation) -> (Transitions, Option<u32>) {
        let mut out = Vec::new();
        if obs.idle_for >= self.config.idle_threshold {
            if !self.idle {
                self.idle = true;
                self.current = None;
                out.push((
                    obs.at.minus(obs.idle_for),
                    EventPayload::IdleStateChanged { idle: true },
                ));
            }
            return (out, None);
        }
        if self.idle {
            self.idle = false;
            out.push((obs.at, EventPayload::IdleStateChanged { idle: false }));
        }
        let Some(w) = obs.window else {
            return (out, None);
        };
        let title = clean_title(&w.title);
        let same_process = self
            .current
            .as_ref()
            .is_some_and(|c| c.pid == w.pid && c.app_id == w.app_id);

        if !same_process {
            let new_pid = self.note_pid(&w, obs.at, &mut out);
            out.push((
                obs.at,
                EventPayload::AppFocused {
                    app_id: w.app_id.clone(),
                    app_name: w.app_name,
                    exe_path: w.exe_path,
                    title: title.clone(),
                },
            ));
            self.current = Some(Current {
                pid: w.pid,
                app_id: w.app_id,
                title,
                pending_title: None,
            });
            return (out, new_pid);
        }

        self.title_change(title, obs.at, &mut out);
        (out, None)
    }

    fn note_pid(
        &mut self,
        w: &ForegroundWindow,
        at: Timestamp,
        out: &mut Transitions,
    ) -> Option<u32> {
        if !self.seen_pids.insert(w.pid) {
            return None;
        }
        if w.process_started_at
            .is_some_and(|t| t >= self.capture_started)
        {
            out.push((
                at,
                EventPayload::AppStarted {
                    app_id: w.app_id.clone(),
                    app_name: w.app_name.clone(),
                },
            ));
        }
        if self.seen_pids.len() > 4096 {
            self.seen_pids.clear();
            self.seen_pids.insert(w.pid);
        }
        Some(w.pid)
    }

    /// Same process: report title changes once they are stable.
    fn title_change(&mut self, title: String, at: Timestamp, out: &mut Transitions) {
        let debounce = millis(self.config.title_debounce);
        let Some(cur) = self.current.as_mut() else {
            return;
        };
        if title == cur.title {
            cur.pending_title = None;
            return;
        }
        let since = match &cur.pending_title {
            Some((pending, since)) if *pending == title => *since,
            _ => {
                cur.pending_title = Some((title.clone(), at));
                at
            }
        };
        if at.millis_since(since) >= debounce {
            out.push((
                since,
                EventPayload::WindowTitleChanged {
                    app_id: cur.app_id.clone(),
                    title: title.clone(),
                },
            ));
            cur.title = title;
            cur.pending_title = None;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CFG: TrackerConfig = TrackerConfig {
        idle_threshold: Duration::from_secs(120),
        title_debounce: Duration::from_secs(2),
    };

    fn win(pid: u32, app: &str, title: &str) -> ForegroundWindow {
        ForegroundWindow {
            pid,
            app_id: app.into(),
            app_name: app.into(),
            exe_path: None,
            title: title.into(),
            process_started_at: Some(Timestamp(0)),
        }
    }

    fn obs(at: i64, w: Option<ForegroundWindow>) -> Observation {
        Observation {
            at: Timestamp(at),
            window: w,
            idle_for: Duration::ZERO,
        }
    }

    fn kinds(events: &[(Timestamp, EventPayload)]) -> Vec<&'static str> {
        events
            .iter()
            .map(|(_, p)| match p {
                EventPayload::AppFocused { .. } => "focused",
                EventPayload::WindowTitleChanged { .. } => "title",
                EventPayload::AppStarted { .. } => "started",
                EventPayload::IdleStateChanged { idle: true } => "idle",
                EventPayload::IdleStateChanged { idle: false } => "active",
                _ => "other",
            })
            .collect()
    }

    #[test]
    fn identical_observations_produce_nothing() {
        let mut t = WindowTracker::new(CFG, Timestamp(1_000));
        let (e, pid) = t.observe(obs(1_000, Some(win(1, "a.exe", "Doc"))));
        assert_eq!(kinds(&e), ["focused"]);
        assert_eq!(pid, Some(1));
        for at in [2_000, 3_000, 4_000] {
            assert!(
                t.observe(obs(at, Some(win(1, "a.exe", "Doc"))))
                    .0
                    .is_empty()
            );
        }
    }

    #[test]
    fn app_switch_is_immediate() {
        let mut t = WindowTracker::new(CFG, Timestamp(1_000));
        t.observe(obs(1_000, Some(win(1, "a.exe", "A"))));
        let (e, _) = t.observe(obs(2_000, Some(win(2, "b.exe", "B"))));
        assert_eq!(kinds(&e), ["focused"]);
        // Switching back to a known pid is a focus but not a new pid.
        let (e, pid) = t.observe(obs(3_000, Some(win(1, "a.exe", "A"))));
        assert_eq!(kinds(&e), ["focused"]);
        assert_eq!(pid, None);
    }

    #[test]
    fn title_changes_are_debounced_and_backdated() {
        let mut t = WindowTracker::new(CFG, Timestamp(0));
        t.observe(obs(0, Some(win(1, "a.exe", "One"))));
        // Flicker: a title that does not persist is ignored.
        assert!(
            t.observe(obs(1_000, Some(win(1, "a.exe", "Loading"))))
                .0
                .is_empty()
        );
        assert!(
            t.observe(obs(2_000, Some(win(1, "a.exe", "One"))))
                .0
                .is_empty()
        );
        // A stable change is reported with the time it first appeared.
        assert!(
            t.observe(obs(3_000, Some(win(1, "a.exe", "Two"))))
                .0
                .is_empty()
        );
        let (e, _) = t.observe(obs(5_000, Some(win(1, "a.exe", "Two"))));
        assert_eq!(kinds(&e), ["title"]);
        assert_eq!(e[0].0, Timestamp(3_000));
        assert!(
            t.observe(obs(6_000, Some(win(1, "a.exe", "Two"))))
                .0
                .is_empty()
        );
    }

    #[test]
    fn zero_debounce_reports_immediately() {
        let mut t = WindowTracker::new(
            TrackerConfig {
                title_debounce: Duration::ZERO,
                ..CFG
            },
            Timestamp(0),
        );
        t.observe(obs(0, Some(win(1, "a.exe", "One"))));
        let (e, _) = t.observe(obs(1_000, Some(win(1, "a.exe", "Two"))));
        assert_eq!(kinds(&e), ["title"]);
    }

    #[test]
    fn idle_and_return() {
        let mut t = WindowTracker::new(CFG, Timestamp(0));
        t.observe(obs(0, Some(win(1, "a.exe", "A"))));
        let mut o = obs(200_000, Some(win(1, "a.exe", "A")));
        o.idle_for = Duration::from_secs(150);
        let (e, _) = t.observe(o.clone());
        assert_eq!(kinds(&e), ["idle"]);
        assert_eq!(e[0].0, Timestamp(50_000), "backdated to last input");
        o.at = Timestamp(210_000);
        assert!(t.observe(o).0.is_empty(), "still idle: nothing new");
        let (e, _) = t.observe(obs(220_000, Some(win(1, "a.exe", "A"))));
        assert_eq!(
            kinds(&e),
            ["active", "focused"],
            "same window refocused after idle"
        );
    }

    #[test]
    fn app_started_only_for_processes_created_during_capture() {
        let mut t = WindowTracker::new(CFG, Timestamp(10_000));
        let mut old = win(1, "old.exe", "x");
        old.process_started_at = Some(Timestamp(5_000));
        assert_eq!(kinds(&t.observe(obs(11_000, Some(old))).0), ["focused"]);
        let mut fresh = win(2, "new.exe", "y");
        fresh.process_started_at = Some(Timestamp(12_000));
        assert_eq!(
            kinds(&t.observe(obs(12_500, Some(fresh))).0),
            ["started", "focused"]
        );
    }

    #[test]
    fn no_window_is_not_an_event() {
        let mut t = WindowTracker::new(CFG, Timestamp(0));
        assert!(t.observe(obs(0, None)).0.is_empty());
    }

    #[test]
    fn reset_reemits_focus() {
        let mut t = WindowTracker::new(CFG, Timestamp(0));
        t.observe(obs(0, Some(win(1, "a.exe", "A"))));
        t.reset(Timestamp(5_000));
        assert_eq!(
            kinds(&t.observe(obs(5_000, Some(win(1, "a.exe", "A")))).0),
            ["focused"]
        );
    }

    #[test]
    fn titles_are_cleaned() {
        assert_eq!(clean_title("  a\u{0}b \t  c\n"), "a b c");
        assert_eq!(
            clean_title(&"x".repeat(2_000)).chars().count(),
            MAX_TITLE_CHARS
        );
    }
}
