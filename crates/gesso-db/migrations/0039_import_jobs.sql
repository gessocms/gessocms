-- Imports of whole sites. A job survives a restart: what it will make is
-- written down before the first piece is made.

CREATE TABLE import_jobs (
    id            TEXT PRIMARY KEY,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    user_id       TEXT REFERENCES users(id) ON DELETE SET NULL,
    state         TEXT NOT NULL CHECK (state IN (
        'reading', 'review', 'running', 'cancelled', 'failed', 'done', 'undoing', 'undone')),
    source        TEXT NOT NULL,                -- name of the file, or address of the feed
    is_feed       INTEGER NOT NULL DEFAULT 0 CHECK (is_feed IN (0, 1)),
    site_url      TEXT,                         -- address of the old site, when somebody gave it
    format        TEXT,                         -- known once the file is read
    choices_json  TEXT NOT NULL DEFAULT '{}',
    snapshot_json TEXT,                         -- the site at the start, so the plan stays the same
    report_json   TEXT,
    problem       TEXT,                         -- why it stopped
    skip_missing  INTEGER NOT NULL DEFAULT 0 CHECK (skip_missing IN (0, 1)),
    is_undo       INTEGER NOT NULL DEFAULT 0 CHECK (is_undo IN (0, 1)),  -- it goes, or went, backwards
    tries         INTEGER NOT NULL DEFAULT 0,   -- starts since the last piece that was finished
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    started_at    INTEGER,
    finished_at   INTEGER
);
CREATE INDEX import_jobs_by_site ON import_jobs(site_id, created_at DESC, id DESC);
CREATE INDEX import_jobs_open ON import_jobs(state, updated_at)
    WHERE state IN ('reading', 'running', 'undoing');

-- One thing the import makes, in the order it is made.
CREATE TABLE import_entries (
    job_id     TEXT NOT NULL REFERENCES import_jobs(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    step       TEXT NOT NULL CHECK (step IN (
        'collection', 'field', 'file', 'item', 'link', 'page', 'template', 'list', 'home',
        'redirect', 'front')),
    collection TEXT NOT NULL DEFAULT '',        -- key in the export
    source     TEXT NOT NULL,                   -- slug, path, address or key in the export
    title      TEXT NOT NULL DEFAULT '',
    target_id  TEXT,                            -- what it became
    state      TEXT NOT NULL DEFAULT 'pending' CHECK (state IN (
        'pending', 'done', 'reused', 'skipped', 'failed', 'undone')),
    live       INTEGER NOT NULL DEFAULT 0 CHECK (live IN (0, 1, 2)),  -- 1 = to publish, 2 = published
    revision   INTEGER,                         -- of the draft as the import left it
    detail     TEXT,                            -- what is different or went wrong
    PRIMARY KEY (job_id, seq)
) WITHOUT ROWID;
CREATE INDEX import_entries_by_state ON import_entries(job_id, state, live, step, seq);
