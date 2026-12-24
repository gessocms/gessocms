-- Links that show a draft to people without an account. Only a hash of the
-- secret in the address is stored.
CREATE TABLE preview_links (
    id            TEXT PRIMARY KEY,
    token_hash    BLOB NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    -- One page or item. Without it the link shows the whole draft site.
    target_kind   TEXT CHECK (target_kind IN ('page', 'item')),
    target_id     TEXT,
    password_hash TEXT,
    comments      INTEGER NOT NULL CHECK (comments IN (0, 1)),
    -- Who it is for, so that the team can tell links apart. Guests never see it.
    note          TEXT CHECK (note IS NULL OR length(note) BETWEEN 1 AND 80),
    -- The link shows no more than this person may share, so it goes with them.
    created_by    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    CHECK ((target_id IS NULL) = (target_kind IS NULL))
);
CREATE INDEX preview_links_site ON preview_links (site_id, created_at DESC);
CREATE INDEX preview_links_target ON preview_links (target_id) WHERE target_id IS NOT NULL;
CREATE INDEX preview_links_creator ON preview_links (created_by);

CREATE TRIGGER pages_deleted_links AFTER DELETE ON pages
BEGIN
    DELETE FROM preview_links WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_links AFTER DELETE ON items
BEGIN
    DELETE FROM preview_links WHERE target_id = OLD.id;
END;

-- A thread that a guest began. Whoever holds the link can read all of it.
ALTER TABLE comment_threads ADD COLUMN link_id TEXT
    REFERENCES preview_links(id) ON DELETE SET NULL;
CREATE INDEX comment_threads_link ON comment_threads (link_id) WHERE link_id IS NOT NULL;
-- What a guest called themselves. Nobody has checked it.
ALTER TABLE comment_messages ADD COLUMN guest_name TEXT
    CHECK (guest_name IS NULL OR length(guest_name) BETWEEN 1 AND 60);

-- News from guests: one row for each link, draft and person until it is read,
-- however much they write.
ALTER TABLE editorial_notifications ADD COLUMN link_id TEXT
    REFERENCES preview_links(id) ON DELETE SET NULL;
-- How many messages it stands for.
ALTER TABLE editorial_notifications ADD COLUMN count INTEGER NOT NULL DEFAULT 1
    CHECK (count >= 1);
-- When a mail went out for it.
ALTER TABLE editorial_notifications ADD COLUMN mailed_at INTEGER;
CREATE INDEX editorial_notifications_link ON editorial_notifications (link_id)
    WHERE link_id IS NOT NULL;
