-- Digital Time Machine — schema v1.
-- All timestamps are INTEGER UTC milliseconds since the Unix epoch.
-- Foreign keys are enforced per connection (PRAGMA foreign_keys = ON).

CREATE TABLE applications (
    id            INTEGER PRIMARY KEY,
    app_key       TEXT    NOT NULL UNIQUE,      -- lower-cased executable file name
    display_name  TEXT    NOT NULL,
    exe_path      TEXT,
    first_seen_at INTEGER NOT NULL
) STRICT;

CREATE TABLE projects (
    id         INTEGER PRIMARY KEY,
    name       TEXT    NOT NULL,
    root_path  TEXT    NOT NULL,
    root_key   TEXT    NOT NULL UNIQUE,          -- normalized root used for matching
    git_path   TEXT,
    created_at INTEGER NOT NULL
) STRICT;

CREATE TABLE sessions (
    id         INTEGER PRIMARY KEY,
    started_at INTEGER NOT NULL,
    ended_at   INTEGER,
    end_reason TEXT,
    CHECK (ended_at IS NULL OR ended_at >= started_at)
) STRICT;
CREATE INDEX sessions_started ON sessions(started_at);

-- One row per period in which one window of one application had focus.
CREATE TABLE activities (
    id             INTEGER PRIMARY KEY,
    session_id     INTEGER NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
    application_id INTEGER NOT NULL REFERENCES applications(id) ON DELETE RESTRICT,
    project_id     INTEGER REFERENCES projects(id) ON DELETE SET NULL,
    title          TEXT    NOT NULL,
    started_at     INTEGER NOT NULL,
    ended_at       INTEGER,
    end_reason     TEXT,
    CHECK (ended_at IS NULL OR ended_at >= started_at),
    UNIQUE (application_id, started_at, title)
) STRICT;
CREATE INDEX activities_started     ON activities(started_at);
CREATE INDEX activities_app_time    ON activities(application_id, started_at);
CREATE INDEX activities_project     ON activities(project_id, started_at);
CREATE INDEX activities_session     ON activities(session_id);

-- Activities are immutable once recorded. The only permitted change is
-- closing an open activity exactly once (ended_at/end_reason from NULL), and
-- the project link being cleared when a project is deleted.
CREATE TRIGGER activities_immutable
BEFORE UPDATE ON activities
WHEN NEW.id IS NOT OLD.id
  OR NEW.session_id IS NOT OLD.session_id
  OR NEW.application_id IS NOT OLD.application_id
  OR NEW.title IS NOT OLD.title
  OR NEW.started_at IS NOT OLD.started_at
  OR (NEW.project_id IS NOT OLD.project_id AND NEW.project_id IS NOT NULL)
  OR (OLD.ended_at IS NOT NULL AND (NEW.ended_at IS NOT OLD.ended_at OR NEW.end_reason IS NOT OLD.end_reason))
BEGIN
    SELECT RAISE(ABORT, 'activities are immutable');
END;

CREATE TRIGGER sessions_close_once
BEFORE UPDATE ON sessions
WHEN NEW.started_at IS NOT OLD.started_at
  OR (OLD.ended_at IS NOT NULL AND (NEW.ended_at IS NOT OLD.ended_at OR NEW.end_reason IS NOT OLD.end_reason))
BEGIN
    SELECT RAISE(ABORT, 'sessions can only be closed once');
END;

-- Application lifecycle observations (only for processes that were focused).
CREATE TABLE app_events (
    id             INTEGER PRIMARY KEY,
    application_id INTEGER NOT NULL REFERENCES applications(id) ON DELETE CASCADE,
    kind           TEXT    NOT NULL CHECK (kind IN ('started', 'closed')),
    occurred_at    INTEGER NOT NULL,
    UNIQUE (application_id, kind, occurred_at)
) STRICT;
CREATE INDEX app_events_time ON app_events(occurred_at);

-- User-controlled privacy rules, including approved folders.
CREATE TABLE privacy_rules (
    id         INTEGER PRIMARY KEY,
    kind       TEXT    NOT NULL CHECK (kind IN ('watch_folder', 'exclude_folder', 'exclude_app', 'exclude_title')),
    value      TEXT    NOT NULL,
    value_key  TEXT    NOT NULL,                 -- normalized value used for uniqueness
    enabled    INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    created_at INTEGER NOT NULL,
    UNIQUE (kind, value_key)
) STRICT;

CREATE TABLE file_events (
    id            INTEGER PRIMARY KEY,
    occurred_at   INTEGER NOT NULL,
    path          TEXT    NOT NULL,
    previous_path TEXT,
    change        TEXT    NOT NULL CHECK (change IN ('created', 'modified', 'deleted', 'renamed')),
    project_id    INTEGER REFERENCES projects(id) ON DELETE SET NULL,
    session_id    INTEGER REFERENCES sessions(id) ON DELETE SET NULL,
    UNIQUE (path, change, occurred_at)
) STRICT;
CREATE INDEX file_events_time    ON file_events(occurred_at);
CREATE INDEX file_events_project ON file_events(project_id, occurred_at);

-- Reserved for the browser extension (Phase 4). Never written in Phase 1.
CREATE TABLE browser_events (
    id          INTEGER PRIMARY KEY,
    occurred_at INTEGER NOT NULL,
    url         TEXT    NOT NULL,
    title       TEXT    NOT NULL,
    session_id  INTEGER REFERENCES sessions(id) ON DELETE SET NULL
) STRICT;
CREATE INDEX browser_events_time ON browser_events(occurred_at);

CREATE TABLE git_events (
    id           INTEGER PRIMARY KEY,
    project_id   INTEGER NOT NULL REFERENCES projects(id) ON DELETE CASCADE,
    kind         TEXT    NOT NULL CHECK (kind IN ('commit', 'branch_changed')),
    branch       TEXT,
    commit_hash  TEXT,
    committed_at INTEGER,
    summary      TEXT,
    observed_at  INTEGER NOT NULL,
    UNIQUE (project_id, commit_hash)
) STRICT;
CREATE INDEX git_events_project_time ON git_events(project_id, observed_at);
CREATE INDEX git_events_committed    ON git_events(committed_at);

-- User-initiated screenshots (Phase 2). Files live next to the database.
CREATE TABLE screenshots (
    id          INTEGER PRIMARY KEY,
    captured_at INTEGER NOT NULL,
    file_name   TEXT    NOT NULL UNIQUE,
    width       INTEGER NOT NULL,
    height      INTEGER NOT NULL,
    session_id  INTEGER REFERENCES sessions(id) ON DELETE SET NULL
) STRICT;

-- Local embeddings for semantic search (Phase 3). Never written in Phase 1.
CREATE TABLE embeddings (
    owner_kind TEXT    NOT NULL,
    owner_id   INTEGER NOT NULL,
    model      TEXT    NOT NULL,
    dims       INTEGER NOT NULL,
    vector     BLOB    NOT NULL,
    PRIMARY KEY (owner_kind, owner_id, model)
) STRICT;

CREATE TABLE settings (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL                          -- JSON
) STRICT;

-- Default exclusions: common password managers. Users may remove them.
INSERT INTO privacy_rules (kind, value, value_key, enabled, created_at) VALUES
    ('exclude_app', 'keepass.exe',     'keepass.exe',     1, 0),
    ('exclude_app', 'keepassxc.exe',   'keepassxc.exe',   1, 0),
    ('exclude_app', '1password.exe',   '1password.exe',   1, 0),
    ('exclude_app', 'bitwarden.exe',   'bitwarden.exe',   1, 0),
    ('exclude_app', 'dashlane.exe',    'dashlane.exe',    1, 0),
    ('exclude_app', 'credentialuibroker.exe', 'credentialuibroker.exe', 1, 0),
    ('exclude_app', 'consent.exe',     'consent.exe',     1, 0);
