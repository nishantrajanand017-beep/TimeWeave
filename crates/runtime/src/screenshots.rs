//! User-initiated screenshots: capture, store, list, read and delete.

use std::io::Write;
use std::path::{Path, PathBuf};

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::event::EventPayload;
use dtm_core::records::ScreenshotRecord;
use dtm_core::time::Timestamp;
use dtm_core::validation;
use dtm_privacy::{Decision, DropReason};
use dtm_screenshot::ScreenshotRequest;
use dtm_storage::NewScreenshot;

use crate::{Runtime, SCREENSHOTS_DIR, id, lock};

/// Most screenshots per page.
pub const MAX_SCREENSHOT_PAGE: i64 = 200;

fn storage_err(what: &str, e: &std::io::Error) -> CoreError {
    CoreError::Storage(format!("{what}: {e}"))
}

/// A plain file name (no directories) safe to join to the screenshots folder.
pub(crate) fn is_plain_file_name(name: &str) -> bool {
    Path::new(name).file_name().is_some_and(|f| f == name) && !name.contains(['/', '\\', ':'])
}

impl Runtime {
    fn screenshots_dir(&self) -> PathBuf {
        self.data_dir.join(SCREENSHOTS_DIR)
    }

    /// Refuse when any window on screen (the one in front or any other
    /// visible one) belongs to an excluded application, has an excluded
    /// title, or is a private browsing window: the capture shows the whole
    /// monitor, so checking only the focused window would not be enough.
    /// If the windows cannot be listed, refuse rather than guess.
    fn check_screen_privacy(&self) -> CoreResult<()> {
        let mut windows = self.adapter.visible_windows()?;
        if let Some(fg) = self.adapter.foreground_window()? {
            windows.push(fg);
        }
        for w in windows {
            let app_name = w.app_name.clone();
            let decision = self.engine.privacy_decision(EventPayload::AppFocused {
                app_id: w.app_id,
                app_name: w.app_name,
                exe_path: None,
                title: w.title,
            });
            match decision {
                // A paused recorder does not block an explicit screenshot.
                Decision::Allow | Decision::Drop(DropReason::Paused) => {}
                Decision::Drop(reason) => {
                    let why = if reason == DropReason::PrivateBrowsing {
                        "is a private browsing window"
                    } else {
                        "is excluded by your privacy settings"
                    };
                    // The app name only; never the window title.
                    return Err(CoreError::PrivacyBlocked {
                        reason: format!(
                            "a window of {app_name} on screen {why}; no screenshot was taken. \
                             Minimize or close it and try again"
                        ),
                    });
                }
            }
        }
        Ok(())
    }

    /// Capture the monitor containing `point` now, because the user asked.
    pub fn take_screenshot(&self, point: Option<(i32, i32)>) -> CoreResult<ScreenshotRecord> {
        if let Err(e) = self.check_screen_privacy() {
            dtm_core::diag::info("screenshot", "refused: excluded or private window", &[]);
            return Err(e);
        }
        let shot = dtm_screenshot::capture(
            &ScreenshotRequest::from_user_action(),
            self.adapter.as_ref(),
            point,
        )?;
        let dir = self.screenshots_dir();
        std::fs::create_dir_all(&dir)
            .map_err(|e| storage_err("cannot create the screenshots folder", &e))?;
        let at = Timestamp::now();
        let mut written: Option<(String, PathBuf)> = None;
        for n in 0..100 {
            let name = format!("screenshot-{}-{n}.png", at.0);
            let path = dir.join(&name);
            match std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(&path)
            {
                Ok(mut f) => {
                    if let Err(e) = f.write_all(&shot.png).and_then(|()| f.sync_all()) {
                        drop(f);
                        let _ = std::fs::remove_file(&path);
                        return Err(storage_err("cannot write the screenshot", &e));
                    }
                    written = Some((name, path));
                    break;
                }
                Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {}
                Err(e) => return Err(storage_err("cannot write the screenshot", &e)),
            }
        }
        let (name, path) =
            written.ok_or_else(|| CoreError::Storage("no free screenshot file name".into()))?;
        let db = lock(&self.db);
        let inserted = db.insert_screenshot(&NewScreenshot {
            captured_at: at,
            file_name: &name,
            width: shot.width,
            height: shot.height,
            session_id: self.recorder.current_session(),
            activity_id: self.recorder.current_activity(),
        });
        let record = inserted.and_then(|sid| db.get_screenshot(sid));
        match record {
            Ok(Some((rec, _))) => Ok(rec),
            Ok(None) => Err(CoreError::Internal("screenshot row vanished".into())),
            Err(e) => {
                let _ = std::fs::remove_file(&path);
                Err(e)
            }
        }
    }

    /// Saved screenshots, newest first.
    pub fn list_screenshots(
        &self,
        before: Option<(i64, i64)>,
        limit_value: i64,
    ) -> CoreResult<Vec<ScreenshotRecord>> {
        let n = u32::try_from(validation::in_range(
            "limit",
            limit_value,
            1,
            MAX_SCREENSHOT_PAGE,
        )?)
        .map_err(|_| CoreError::invalid("limit", "out of range"))?;
        let before = before
            .map(|(t, i)| Ok::<_, CoreError>((Timestamp(t), id("before", i)?)))
            .transpose()?;
        lock(&self.db).list_screenshots(before, n)
    }

    /// PNG bytes of a saved screenshot.
    pub fn screenshot_png(&self, screenshot_id: i64) -> CoreResult<Vec<u8>> {
        let screenshot_id = id("id", screenshot_id)?;
        let (_, file) = lock(&self.db)
            .get_screenshot(screenshot_id)?
            .ok_or_else(|| CoreError::invalid("id", "no such screenshot"))?;
        if !is_plain_file_name(&file) {
            return Err(CoreError::Internal(
                "unexpected screenshot file name".into(),
            ));
        }
        std::fs::read(self.screenshots_dir().join(&file)).map_err(|e| {
            if e.kind() == std::io::ErrorKind::NotFound {
                CoreError::Storage("the screenshot file is missing".into())
            } else {
                storage_err("cannot read the screenshot", &e)
            }
        })
    }

    /// Permanently delete one screenshot (file and row).
    pub fn delete_screenshot(&self, screenshot_id: i64) -> CoreResult<()> {
        let screenshot_id = id("id", screenshot_id)?;
        let db = lock(&self.db);
        let (_, file) = db
            .get_screenshot(screenshot_id)?
            .ok_or_else(|| CoreError::invalid("id", "no such screenshot"))?;
        if is_plain_file_name(&file) {
            match std::fs::remove_file(self.screenshots_dir().join(&file)) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(storage_err("cannot delete the screenshot file", &e)),
            }
        }
        db.delete_screenshot(screenshot_id)?;
        Ok(())
    }
}
