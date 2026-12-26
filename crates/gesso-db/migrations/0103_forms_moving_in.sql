-- Forms of the old site come in with an import and go again when it is taken
-- back, so they are a step of their own.
CREATE TABLE import_entries_next (
    job_id     TEXT NOT NULL REFERENCES import_jobs(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    step       TEXT NOT NULL CHECK (step IN (
        'collection', 'field', 'file', 'form', 'aside', 'item', 'link', 'page', 'template', 'list',
        'home', 'redirect', 'look', 'front')),
    collection TEXT NOT NULL DEFAULT '',        -- key in the export
    source     TEXT NOT NULL,                   -- slug, path, address or key in the export
    title      TEXT NOT NULL DEFAULT '',
    target_id  TEXT,                            -- what it became
    state      TEXT NOT NULL DEFAULT 'pending' CHECK (state IN (
        'pending', 'done', 'reused', 'skipped', 'failed', 'undone')),
    live       INTEGER NOT NULL DEFAULT 0 CHECK (live IN (0, 1, 2)),  -- 1 = to publish, 2 = published
    revision   INTEGER,                         -- of the draft as the import left it
    detail     TEXT,                            -- what is different or went wrong
    memo       TEXT,                            -- what the undo of this step needs to know
    PRIMARY KEY (job_id, seq)
) WITHOUT ROWID;
INSERT INTO import_entries_next (job_id, seq, step, collection, source, title, target_id, state,
                                 live, revision, detail, memo)
    SELECT job_id, seq, step, collection, source, title, target_id, state, live, revision, detail,
           memo
    FROM import_entries;
DROP TABLE import_entries;
ALTER TABLE import_entries_next RENAME TO import_entries;
CREATE INDEX import_entries_by_state ON import_entries(job_id, state, live, step, seq);
