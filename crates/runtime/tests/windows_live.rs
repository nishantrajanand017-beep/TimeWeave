//! Live end-to-end check on a real Windows desktop: the real Win32 adapter,
//! capture engine, recorder and SQLite database, driven by real windows.
//!
//! It opens small, clearly labelled windows ("DTM live check …"), so it is
//! `#[ignore]`d by default. Run it explicitly on an unlocked desktop:
//!
//! ```powershell
//! cargo test -p dtm-runtime --test windows_live -- --ignored --nocapture
//! ```
//!
//! Only data from these test windows is asserted on; the temporary database
//! is deleted at the end. Other windows that happen to be focused may be
//! recorded into the temporary database and are discarded with it.
#![cfg(windows)]
#![allow(
    clippy::expect_used,
    clippy::print_stdout,
    reason = "manual live test: setup failures abort, progress is printed"
)]

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use dtm_core::records::ActivityRecord;
use dtm_runtime::{CaptureSettings, Runtime};

const PREFIX: &str = "DTM live check";

/// Open a small window titled `title` that activates itself and closes after `secs`.
fn show_window(title: &str, secs: u32) -> Child {
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $f = New-Object System.Windows.Forms.Form; $f.Text = '{title}'; \
         $f.Width = 360; $f.Height = 120; $f.TopMost = $true; \
         $t = New-Object System.Windows.Forms.Timer; $t.Interval = {ms}; \
         $t.Add_Tick({{ $f.Close() }}); $t.Start(); \
         $f.Add_Shown({{ $f.Activate() }}); [void]$f.ShowDialog()",
        ms = secs * 1000
    );
    Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .spawn()
        .expect("spawn powershell")
}

fn live_titles(rt: &Runtime) -> Vec<String> {
    rt.recent_activities(500)
        .expect("query")
        .into_iter()
        .rev()
        .filter(|a| a.title.starts_with(PREFIX))
        .map(|a| a.title)
        .collect()
}

fn wait_until(timeout: Duration, mut f: impl FnMut() -> bool) -> bool {
    let end = Instant::now() + timeout;
    while Instant::now() < end {
        if f() {
            return true;
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    false
}

fn show_and_wait(rt: &Runtime, title: &str) -> bool {
    let mut child = show_window(title, 4);
    let seen = wait_until(Duration::from_secs(12), || {
        live_titles(rt).iter().any(|t| t == title)
    });
    let _ = child.wait();
    seen
}

#[test]
#[ignore = "opens real windows on the desktop; run with --ignored"]
fn real_windows_are_recorded_paused_and_persisted() {
    let data = tempfile::tempdir().expect("data dir");
    let approved = tempfile::tempdir().expect("approved dir");
    let unapproved = tempfile::tempdir().expect("unapproved dir");
    let adapter = dtm_platform::current();

    {
        let rt = Runtime::new(data.path(), adapter.clone()).expect("runtime");
        rt.update_capture_settings(CaptureSettings {
            poll_interval_ms: 250,
            idle_threshold_secs: 300,
            session_gap_minutes: 10,
        })
        .expect("settings");
        rt.approve_folder(approved.path()).expect("approve folder");
        rt.start_capture().expect("start");
        println!("capture: {:?}", rt.capture_status());

        // 1. App switching creates records.
        let a = format!("{PREFIX} A");
        let b = format!("{PREFIX} B");
        assert!(show_and_wait(&rt, &a), "window A was not recorded");
        assert!(show_and_wait(&rt, &b), "window B was not recorded");

        // 2. Only the approved folder is monitored.
        std::fs::write(approved.path().join("inside.txt"), b"x").expect("write");
        std::fs::write(unapproved.path().join("outside.txt"), b"x").expect("write");
        let files = |rt: &Runtime| {
            let now = dtm_core::time::Timestamp::now().0;
            rt.file_events(now - 3_600_000, now + 60_000, None, 100)
                .expect("files")
        };
        assert!(
            wait_until(Duration::from_secs(10), || files(&rt)
                .iter()
                .any(|f| f.path.ends_with("inside.txt"))),
            "approved folder change not recorded"
        );
        std::thread::sleep(Duration::from_secs(2));
        let recorded = files(&rt);
        assert!(
            !recorded.iter().any(|f| f.path.contains("outside")),
            "unapproved folder was monitored: {recorded:?}"
        );

        // 3. Pause records nothing; resume records again.
        rt.pause_capture().expect("pause");
        let c = format!("{PREFIX} C (while paused)");
        assert!(
            !show_and_wait(&rt, &c),
            "a window was recorded while paused"
        );
        rt.resume_capture().expect("resume");
        let d = format!("{PREFIX} D");
        assert!(
            show_and_wait(&rt, &d),
            "window D was not recorded after resume"
        );

        rt.shutdown();
        println!("recorded test windows: {:?}", live_titles(&rt));
    }

    // 4. Records persist across a restart, and are closed.
    let rt = Runtime::new(data.path(), adapter).expect("reopen");
    let rows: Vec<ActivityRecord> = rt
        .recent_activities(500)
        .expect("query")
        .into_iter()
        .filter(|a| a.title.starts_with(PREFIX))
        .collect();
    let titles: Vec<&str> = rows.iter().map(|a| a.title.as_str()).collect();
    println!("after restart: {titles:?}");
    for expected in ["A", "B", "D"] {
        assert!(
            titles.contains(&format!("{PREFIX} {expected}").as_str()),
            "{expected} missing after restart"
        );
    }
    assert!(!titles.iter().any(|t| t.contains("while paused")));
    assert!(
        rows.iter().all(|a| a.ended_at.is_some()),
        "open activity after shutdown"
    );
    assert!(rows.iter().all(|a| a.app_id == "powershell.exe"));
}
