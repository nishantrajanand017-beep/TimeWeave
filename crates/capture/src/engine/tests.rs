//! Engine tests with a scripted platform adapter and a recording sink.
//! All window data here is synthetic.

use std::sync::Mutex;
use std::time::{Duration, Instant};

use dtm_core::error::CoreResult;
use dtm_core::event::{ActivityEvent, CaptureState, EventPayload};
use dtm_core::time::Timestamp;
use dtm_platform::{ForegroundWindow, OsFamily, PlatformAdapter, ProcessWatch, RawImage};
use dtm_privacy::PrivacySettings;

use super::*;

#[derive(Debug, Default)]
struct FakeAdapter {
    window: Mutex<Option<ForegroundWindow>>,
}

impl FakeAdapter {
    fn show(&self, pid: u32, app: &str, title: &str) {
        *self.window.lock().unwrap() = Some(ForegroundWindow {
            pid,
            app_id: app.into(),
            app_name: app.into(),
            exe_path: None,
            title: title.into(),
            process_started_at: None,
        });
    }
}

impl PlatformAdapter for FakeAdapter {
    fn os(&self) -> OsFamily {
        OsFamily::current()
    }
    fn foreground_window(&self) -> CoreResult<Option<ForegroundWindow>> {
        Ok(self.window.lock().unwrap().clone())
    }
    fn visible_windows(&self) -> CoreResult<Vec<ForegroundWindow>> {
        Ok(Vec::new())
    }
    fn idle_duration(&self) -> CoreResult<Duration> {
        Ok(Duration::ZERO)
    }
    fn watch_process(&self, _pid: u32) -> Option<Box<dyn ProcessWatch>> {
        None
    }
    fn capture_screen(&self, _point: Option<(i32, i32)>) -> CoreResult<RawImage> {
        unreachable!("never called")
    }
}

#[derive(Default)]
struct Sink {
    events: Mutex<Vec<ActivityEvent>>,
    suppressed: Mutex<usize>,
}

impl EventSink for Sink {
    fn accept(&self, event: ActivityEvent) -> CoreResult<()> {
        self.events.lock().unwrap().push(event);
        Ok(())
    }
    fn suppressed(&self, _at: Timestamp) -> CoreResult<()> {
        *self.suppressed.lock().unwrap() += 1;
        Ok(())
    }
}

impl Sink {
    fn focused_titles(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match &e.payload {
                EventPayload::AppFocused { title, .. } => Some(title.clone()),
                _ => None,
            })
            .collect()
    }
    fn states(&self) -> Vec<CaptureState> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match e.payload {
                EventPayload::CaptureStateChanged { state } => Some(state),
                _ => None,
            })
            .collect()
    }
    fn files(&self) -> Vec<String> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter_map(|e| match &e.payload {
                EventPayload::FileChanged { path, .. } => Some(path.clone()),
                _ => None,
            })
            .collect()
    }
}

fn fast() -> CaptureConfig {
    CaptureConfig {
        poll_interval: Duration::from_millis(20),
        title_debounce: Duration::ZERO,
        ..CaptureConfig::default()
    }
}

fn engine(privacy: PrivacySettings) -> (CaptureEngine, Arc<FakeAdapter>, Arc<Sink>) {
    let adapter = Arc::new(FakeAdapter::default());
    let sink = Arc::new(Sink::default());
    let e = CaptureEngine::new(adapter.clone(), sink.clone(), privacy, fast());
    (e, adapter, sink)
}

fn wait_for(mut cond: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(5);
    while Instant::now() < deadline {
        if cond() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    false
}

#[test]
fn lifecycle_transitions_and_errors() {
    let (e, _a, sink) = engine(PrivacySettings::default());
    assert_eq!(e.state(), CaptureState::Stopped);
    assert!(e.pause().is_err(), "cannot pause when stopped");
    assert!(e.resume().is_err());
    assert!(e.stop().is_err());

    e.start().unwrap();
    assert_eq!(e.state(), CaptureState::Running);
    assert!(e.start().is_err(), "double start rejected");
    e.pause().unwrap();
    assert_eq!(e.state(), CaptureState::Paused);
    assert!(e.pause().is_err());
    assert!(e.start().is_err(), "start while paused rejected");
    e.resume().unwrap();
    e.stop().unwrap();
    assert_eq!(e.state(), CaptureState::Stopped);
    e.shutdown(); // idempotent
    assert_eq!(
        sink.states(),
        [
            CaptureState::Running,
            CaptureState::Paused,
            CaptureState::Running,
            CaptureState::Stopped
        ]
    );
    assert!(e.status().since.is_some());
}

#[test]
fn records_transitions_not_repeats() {
    let (e, adapter, sink) = engine(PrivacySettings::default());
    adapter.show(1, "a.exe", "First");
    e.start().unwrap();
    assert!(wait_for(|| sink.focused_titles() == ["First"]));
    std::thread::sleep(Duration::from_millis(150)); // many polls, no change
    assert_eq!(sink.focused_titles(), ["First"]);
    adapter.show(2, "b.exe", "Second");
    assert!(wait_for(|| sink.focused_titles() == ["First", "Second"]));
    e.stop().unwrap();
}

#[test]
fn pause_stops_observation_and_resume_refocuses() {
    let (e, adapter, sink) = engine(PrivacySettings::default());
    adapter.show(1, "a.exe", "Before");
    e.start().unwrap();
    assert!(wait_for(|| sink.focused_titles().len() == 1));
    e.pause().unwrap();
    adapter.show(2, "b.exe", "During pause");
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !sink.focused_titles().contains(&"During pause".to_string()),
        "nothing observed while paused"
    );
    e.resume().unwrap();
    assert!(wait_for(|| sink
        .focused_titles()
        .last()
        .map(String::as_str)
        == Some("During pause")));
    e.stop().unwrap();
}

#[test]
fn no_events_after_stopped() {
    let (e, adapter, sink) = engine(PrivacySettings::default());
    adapter.show(1, "a.exe", "x");
    e.start().unwrap();
    assert!(wait_for(|| !sink.focused_titles().is_empty()));
    e.stop().unwrap();
    let n = sink.events.lock().unwrap().len();
    adapter.show(2, "b.exe", "after stop");
    std::thread::sleep(Duration::from_millis(150));
    let events = sink.events.lock().unwrap();
    assert_eq!(events.len(), n);
    assert!(matches!(
        events.last().unwrap().payload,
        EventPayload::CaptureStateChanged {
            state: CaptureState::Stopped
        }
    ));
}

#[test]
fn excluded_app_is_suppressed_not_recorded() {
    let (e, adapter, sink) = engine(PrivacySettings {
        excluded_apps: vec!["secret.exe".into()],
        ..Default::default()
    });
    adapter.show(1, "a.exe", "Visible");
    e.start().unwrap();
    assert!(wait_for(|| sink.focused_titles().len() == 1));
    adapter.show(2, "secret.exe", "Hidden");
    assert!(wait_for(|| *sink.suppressed.lock().unwrap() == 1));
    assert_eq!(sink.focused_titles(), ["Visible"]);
    e.stop().unwrap();
}

#[test]
fn private_browsing_is_suppressed() {
    let (e, adapter, sink) = engine(PrivacySettings::default());
    adapter.show(1, "browser.exe", "New Incognito tab - Browser");
    e.start().unwrap();
    assert!(wait_for(|| *sink.suppressed.lock().unwrap() == 1));
    assert!(sink.focused_titles().is_empty());
    e.stop().unwrap();
}

#[test]
fn only_approved_folders_are_monitored() {
    let approved = tempfile::tempdir().unwrap();
    let unapproved = tempfile::tempdir().unwrap();
    let (e, _a, sink) = engine(PrivacySettings {
        watched_roots: vec![approved.path().to_string_lossy().into_owned()],
        ..Default::default()
    });
    e.start().unwrap();
    assert_eq!(e.status().watched_folders, 1);
    std::fs::write(unapproved.path().join("outside.txt"), b"x").unwrap();
    std::fs::write(approved.path().join("inside.txt"), b"x").unwrap();
    assert!(wait_for(|| sink
        .files()
        .iter()
        .any(|p| p.ends_with("inside.txt"))));
    std::thread::sleep(Duration::from_millis(200));
    assert!(
        !sink.files().iter().any(|p| p.contains("outside")),
        "unapproved folder must not produce events"
    );
    e.stop().unwrap();
}

#[test]
fn excluded_subfolder_and_noise_are_dropped() {
    let root = tempfile::tempdir().unwrap();
    let private = root.path().join("private");
    std::fs::create_dir(&private).unwrap();
    let (e, _a, sink) = engine(PrivacySettings {
        watched_roots: vec![root.path().to_string_lossy().into_owned()],
        excluded_folders: vec![private.to_string_lossy().into_owned()],
        ..Default::default()
    });
    e.start().unwrap();
    std::fs::write(private.join("hidden.txt"), b"x").unwrap();
    std::fs::write(root.path().join("~$lock.docx"), b"x").unwrap();
    std::fs::write(root.path().join("visible.txt"), b"x").unwrap();
    assert!(wait_for(|| sink
        .files()
        .iter()
        .any(|p| p.ends_with("visible.txt"))));
    std::thread::sleep(Duration::from_millis(200));
    let files = sink.files();
    assert!(!files.iter().any(|p| p.contains("hidden")), "{files:?}");
    assert!(!files.iter().any(|p| p.contains("~$")), "{files:?}");
    e.stop().unwrap();
}

#[test]
fn paused_engine_watches_no_folders() {
    let root = tempfile::tempdir().unwrap();
    let (e, _a, sink) = engine(PrivacySettings {
        watched_roots: vec![root.path().to_string_lossy().into_owned()],
        ..Default::default()
    });
    e.start().unwrap();
    e.pause().unwrap();
    std::fs::write(root.path().join("while-paused.txt"), b"x").unwrap();
    std::thread::sleep(Duration::from_millis(300));
    assert!(sink.files().is_empty());
    e.stop().unwrap();
}

#[test]
fn missing_folder_is_reported() {
    let (e, _a, _s) = engine(PrivacySettings {
        watched_roots: vec!["C:/definitely/not/a/real/folder/dtm".into()],
        ..Default::default()
    });
    e.start().unwrap();
    let status = e.status();
    assert_eq!(status.watched_folders, 0);
    assert_eq!(status.folder_errors.len(), 1);
    e.stop().unwrap();
}
