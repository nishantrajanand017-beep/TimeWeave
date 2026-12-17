-- Digital Time Machine — schema v3 (Phase 2).
-- Browser events from the companion extension and links from browser events
-- and screenshots to the activity that was in the foreground. Additive only:
-- no existing data is changed.

ALTER TABLE browser_events ADD COLUMN kind TEXT NOT NULL DEFAULT 'navigation'
    CHECK (kind IN ('navigation', 'activation'));
ALTER TABLE browser_events ADD COLUMN domain TEXT NOT NULL DEFAULT '';
ALTER TABLE browser_events ADD COLUMN browser TEXT NOT NULL DEFAULT 'chrome';
ALTER TABLE browser_events ADD COLUMN activity_id INTEGER REFERENCES activities(id) ON DELETE SET NULL;
CREATE INDEX browser_events_activity ON browser_events(activity_id);

ALTER TABLE screenshots ADD COLUMN activity_id INTEGER REFERENCES activities(id) ON DELETE SET NULL;
CREATE INDEX screenshots_time ON screenshots(captured_at);

-- Session navigation in the activity detail view.
CREATE INDEX activities_session_time ON activities(session_id, started_at);
