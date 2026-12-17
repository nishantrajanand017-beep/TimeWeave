//! Event processing: from gated events to stored records.
//!
//! * [`Stage`]/[`Pipeline`] — validation (and future normalization stages)
//!   applied to every event before it is recorded.
//! * [`session::Sessionizer`] — groups activity into sessions split by a
//!   configurable inactivity gap.
//! * [`project::ProjectMatcher`] — associates activities, files and Git
//!   events with registered projects.
//! * [`recorder::Recorder`] — the `EventSink` that turns events into rows:
//!   it closes the previous activity, opens the next, manages sessions and
//!   writes file/Git/application events, each in one transaction.

pub mod project;
pub mod recorder;
pub mod session;

use dtm_core::error::{CoreError, CoreResult};
use dtm_core::event::ActivityEvent;

pub use recorder::{BrowserVisit, Recorder};

/// One transformation step. Returning `Ok(None)` drops the event.
pub trait Stage: Send + Sync {
    fn name(&self) -> &'static str;
    fn apply(&self, event: ActivityEvent) -> CoreResult<Option<ActivityEvent>>;
}

/// Rejects events whose schema version or source is inconsistent.
#[derive(Debug, Default)]
pub struct ValidateStage;

impl Stage for ValidateStage {
    fn name(&self) -> &'static str {
        "validate"
    }

    fn apply(&self, event: ActivityEvent) -> CoreResult<Option<ActivityEvent>> {
        if event.is_consistent() {
            Ok(Some(event))
        } else {
            Err(CoreError::invalid("event", "inconsistent event"))
        }
    }
}

/// Ordered list of stages.
#[derive(Default)]
pub struct Pipeline {
    stages: Vec<Box<dyn Stage>>,
}

impl std::fmt::Debug for Pipeline {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list()
            .entries(self.stages.iter().map(|s| s.name()))
            .finish()
    }
}

impl Pipeline {
    /// The pipeline used by the application.
    pub fn standard() -> Self {
        Self::default().with(ValidateStage)
    }

    #[must_use]
    pub fn with(mut self, stage: impl Stage + 'static) -> Self {
        self.stages.push(Box::new(stage));
        self
    }

    pub fn run(&self, event: ActivityEvent) -> CoreResult<Option<ActivityEvent>> {
        let mut current = event;
        for stage in &self.stages {
            match stage.apply(current)? {
                Some(next) => current = next,
                None => return Ok(None),
            }
        }
        Ok(Some(current))
    }
}

#[cfg(test)]
mod tests {
    use dtm_core::event::{EventPayload, EventSource};
    use dtm_core::time::Timestamp;

    use super::*;

    #[test]
    fn standard_pipeline_rejects_inconsistent_events() {
        let mut event = ActivityEvent::new(
            "e",
            Timestamp(0),
            EventPayload::ScreenshotCaptured {
                screenshot_id: "s".into(),
            },
        );
        let pipeline = Pipeline::standard();
        assert!(pipeline.run(event.clone()).unwrap().is_some());
        event.source = EventSource::Git;
        assert!(pipeline.run(event).is_err());
    }
}
