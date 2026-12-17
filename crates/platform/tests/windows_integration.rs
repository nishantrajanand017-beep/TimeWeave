//! Integration tests against the real Windows APIs. They observe this
//! machine's state but assert only structural properties, never content.
#![cfg(windows)]

use std::process::Command;
use std::time::{Duration, Instant};

use dtm_platform::{OsFamily, current};

#[test]
fn foreground_query_never_fails() {
    let adapter = current();
    assert_eq!(adapter.os(), OsFamily::Windows);
    // There may or may not be a foreground window (e.g. on a locked
    // session); either way the call must succeed.
    if let Some(w) = adapter.foreground_window().unwrap() {
        assert!(w.pid != 0);
        assert!(!w.app_id.is_empty());
        assert_eq!(w.app_id, w.app_id.to_lowercase());
    }
}

#[test]
fn idle_duration_is_plausible() {
    let idle = current().idle_duration().unwrap();
    assert!(idle < Duration::from_hours(24 * 50));
}

#[test]
fn process_watch_detects_exit() {
    let adapter = current();
    let own = adapter
        .watch_process(std::process::id())
        .expect("can watch self");
    assert!(!own.has_exited());

    let mut child = Command::new("cmd")
        .args(["/C", "ping -n 2 127.0.0.1 >NUL"])
        .spawn()
        .unwrap();
    let watch = adapter.watch_process(child.id()).expect("can watch child");
    assert!(!watch.has_exited());
    child.wait().unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while !watch.has_exited() {
        assert!(Instant::now() < deadline, "exit not detected");
        std::thread::sleep(Duration::from_millis(50));
    }
}

#[test]
fn nonexistent_process_cannot_be_watched() {
    // PID 0 is the idle process and never openable; must not panic.
    assert!(current().watch_process(0).is_none());
}

/// Takes a real screenshot into memory (never written anywhere). Ignored by
/// default because it reads the screen; run with `--ignored`.
#[test]
#[ignore = "reads the screen; run explicitly with --ignored"]
fn screen_capture_returns_a_full_monitor_image() {
    let image = dtm_platform::current().capture_screen(None).unwrap();
    assert!(
        image.width >= 640 && image.height >= 480,
        "{}x{}",
        image.width,
        image.height
    );
    assert_eq!(
        image.rgba.len(),
        image.width as usize * image.height as usize * 4
    );
    assert!(
        image.rgba.as_chunks::<4>().0.iter().all(|p| p[3] == 255),
        "opaque"
    );
    assert!(
        image
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .any(|p| p[..3] != [0, 0, 0]),
        "not all black"
    );
}

#[test]
fn visible_windows_lists_on_screen_windows_with_owners() {
    let adapter = dtm_platform::current();
    let windows = adapter.visible_windows().expect("list windows");
    // The taskbar is a visible top-level window on any interactive desktop.
    assert!(!windows.is_empty(), "at least one visible window");
    assert!(windows.iter().all(|w| w.pid != 0 && !w.app_id.is_empty()));
    assert!(
        windows.iter().any(|w| w.app_id == "explorer.exe"),
        "taskbar owner listed"
    );
}
