-- Files that an app brings with a change. Until one is here, the drafts and
-- edits of the change name it by its id, which stands in the place of the id of
-- a file of the library: 64 hexadecimal digits that are the hash of nothing.
CREATE TABLE change_files (
    id          TEXT PRIMARY KEY CHECK (length(id) = 64),
    set_id      TEXT NOT NULL REFERENCES change_sets (id) ON DELETE CASCADE,
    name        TEXT NOT NULL,
    alt         TEXT NOT NULL DEFAULT '',
    kind        TEXT NOT NULL,              -- of the media library: what it has to be
    -- Where a person agrees to load it from. NULL: the app sends it.
    url         TEXT,
    -- Of the address that takes it, once.
    token_hash  BLOB,
    token_until INTEGER,
    media_id    TEXT REFERENCES media (id) ON DELETE SET NULL,
    -- The library did not have it before, and nobody has kept it so far.
    brought     INTEGER NOT NULL DEFAULT 0 CHECK (brought IN (0, 1)),
    created_at  INTEGER NOT NULL
);
CREATE INDEX change_files_set_idx ON change_files (set_id);
CREATE INDEX change_files_media_idx ON change_files (media_id) WHERE media_id IS NOT NULL;
CREATE UNIQUE INDEX change_files_token_idx ON change_files (token_hash)
    WHERE token_hash IS NOT NULL;
