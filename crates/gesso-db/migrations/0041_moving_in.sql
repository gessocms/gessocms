-- Imports make room for what was public at the old site, and set up the menu
-- and the header. Both are steps of their own, so that they can be taken back.
CREATE TABLE import_entries_next (
    job_id     TEXT NOT NULL REFERENCES import_jobs(id) ON DELETE CASCADE,
    seq        INTEGER NOT NULL,
    step       TEXT NOT NULL CHECK (step IN (
        'collection', 'field', 'file', 'aside', 'item', 'link', 'page', 'template', 'list',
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
                                 live, revision, detail)
    SELECT job_id, seq, step, collection, source, title, target_id, state, live, revision, detail
    FROM import_entries;
DROP TABLE import_entries;
ALTER TABLE import_entries_next RENAME TO import_entries;
CREATE INDEX import_entries_by_state ON import_entries(job_id, state, live, step, seq);

-- Taken off the list by somebody. What it brought in stays known, so that the
-- same export does not bring it in twice.
ALTER TABLE import_jobs ADD COLUMN is_hidden INTEGER NOT NULL DEFAULT 0 CHECK (is_hidden IN (0, 1));

-- The old site used to be known from the report only.
UPDATE import_jobs SET site_url = json_extract(report_json, '$.site_url')
    WHERE site_url IS NULL AND report_json IS NOT NULL;
