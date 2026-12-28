-- What another installation of this site sent here with `gesso promote`: which
-- drafts it changed and how each was before, so that all of it can be taken
-- back. What goes online from it is a release.
CREATE TABLE promotions (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    release_id TEXT REFERENCES releases(id) ON DELETE SET NULL,
    -- The address it came from, as the person who sent it gave it.
    source     TEXT NOT NULL,
    entries    TEXT NOT NULL CHECK (json_valid(entries)),
    created_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    undone_at  INTEGER
);
CREATE INDEX promotions_site ON promotions (site_id, created_at DESC);

-- A picture is written anew when it is stored, so the same one has another id
-- after it was sent on. Without this, a page that shows it would look different
-- forever.
CREATE TABLE promoted_files (
    theirs TEXT PRIMARY KEY CHECK (length(theirs) = 64),
    ours   TEXT NOT NULL REFERENCES media(id) ON DELETE CASCADE
);
CREATE INDEX promoted_files_ours ON promoted_files (ours);
