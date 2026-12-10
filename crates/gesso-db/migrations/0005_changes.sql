-- Change log (issue #13). Inverse is applied on undo. target_id is not an FK
-- so a later delete of the page or item still leaves the row.

CREATE TABLE IF NOT EXISTS changes (
    id          TEXT PRIMARY KEY,
    site_id     TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id   TEXT NOT NULL,
    patch_json  TEXT NOT NULL CHECK (json_valid(patch_json)),
    source      TEXT NOT NULL CHECK (source IN ('user', 'ai')),
    status      TEXT NOT NULL CHECK (status IN ('proposed', 'kept', 'undone')),
    created_at  INTEGER NOT NULL
);

CREATE INDEX IF NOT EXISTS changes_target_idx
    ON changes (target_kind, target_id, created_at DESC);

CREATE INDEX IF NOT EXISTS changes_site_idx ON changes (site_id);
