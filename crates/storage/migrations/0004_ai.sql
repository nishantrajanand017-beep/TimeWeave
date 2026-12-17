-- Digital Time Machine — schema v4 (Phase 3): local semantic search.
-- One row per distinct searchable text: an application + window title, or a
-- web page title + domain. Embeddings computed by the local model reference
-- these rows (embeddings.owner_kind = 'doc'). Rows are removed together with
-- the last activity or page they describe. Additive only.

CREATE TABLE semantic_docs (
    id             INTEGER PRIMARY KEY AUTOINCREMENT,   -- ids are never reused
    doc_key        TEXT    NOT NULL UNIQUE,
    kind           TEXT    NOT NULL CHECK (kind IN ('activity', 'page')),
    application_id INTEGER REFERENCES applications(id) ON DELETE CASCADE,
    domain         TEXT,
    title          TEXT    NOT NULL,
    text           TEXT    NOT NULL,
    created_at     INTEGER NOT NULL
) STRICT;

CREATE INDEX semantic_docs_app_title ON semantic_docs(application_id, title);
CREATE INDEX semantic_docs_page ON semantic_docs(domain, title);

-- Looking up the activities / pages a text describes.
CREATE INDEX activities_app_title ON activities(application_id, title);
CREATE INDEX browser_events_domain_title ON browser_events(domain, title);
