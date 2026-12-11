-- Change log and named versions (issue #9).
-- `versions` already exists from #2 (generic page/item snapshots). This adds a
-- display `name` and a page-scoped `changes` table (patch + inverse).

CREATE TABLE IF NOT EXISTS changes (
    id            TEXT PRIMARY KEY,
    page_id       TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    source        TEXT NOT NULL CHECK (source IN ('user', 'ai')),
    status        TEXT NOT NULL CHECK (status IN ('proposed', 'kept', 'undone')),
    patch_json    TEXT NOT NULL
                  CHECK (json_valid(patch_json) AND json_type(patch_json) = 'array'),
    inverse_json  TEXT NOT NULL
                  CHECK (json_valid(inverse_json) AND json_type(inverse_json) = 'array'),
    created_by    TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    kept_seq      INTEGER
);

CREATE INDEX IF NOT EXISTS changes_page_created_idx
    ON changes (page_id, created_at DESC, id DESC);

CREATE INDEX IF NOT EXISTS changes_site_idx ON changes (site_id);

CREATE INDEX IF NOT EXISTS changes_page_status_idx ON changes (page_id, status);

CREATE INDEX IF NOT EXISTS changes_page_kept_seq_idx
    ON changes (page_id, kept_seq);

-- Empty string = unnamed snapshots created before named versions existed.
ALTER TABLE versions ADD COLUMN name TEXT NOT NULL DEFAULT '';
