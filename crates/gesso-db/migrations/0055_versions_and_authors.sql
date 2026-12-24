-- A version is kept because somebody named it, because it went online, or as a
-- safety copy before something replaced a draft. Each kind has its own limit.
ALTER TABLE versions ADD COLUMN kind TEXT NOT NULL DEFAULT 'named'
    CHECK (kind IN ('named', 'published', 'safety'));
-- Of a published version: whose changes went online with it (pending_authors).
ALTER TABLE versions ADD COLUMN authors_json TEXT
    CHECK (authors_json IS NULL OR json_valid(authors_json));
-- Of a published version: when visitors first saw it (published_at).
ALTER TABLE versions ADD COLUMN live_at INTEGER;
UPDATE versions SET kind = 'published', live_at = created_at
    WHERE target_kind = 'item' AND name = '';
UPDATE versions SET kind = 'safety'
    WHERE target_kind = 'item' AND name IN ('Before a bulk change', 'Before a restore');
CREATE INDEX versions_kind_idx ON versions (target_id, kind, created_at DESC, id DESC);

-- Whose changes a draft holds since it was last published. Only publishing
-- empties this: draft_editors is emptied by an approval too.
CREATE TABLE pending_authors (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id   TEXT NOT NULL,
    user_id     TEXT NOT NULL,            -- '' for an agent on its own
    agent       TEXT NOT NULL DEFAULT '', -- name of that agent
    change_id   TEXT NOT NULL DEFAULT '', -- the suggestion that was kept or written
    edits       INTEGER NOT NULL,
    at          INTEGER NOT NULL,
    PRIMARY KEY (target_id, user_id, agent, change_id)
) WITHOUT ROWID;
INSERT INTO pending_authors (target_kind, target_id, user_id, edits, at)
    SELECT e.target_kind, e.target_id, coalesce(e.actor, ''), count(*), max(e.at)
    FROM edits e
    WHERE e.at > coalesce((SELECT published_at FROM pages WHERE id = e.target_id),
                          (SELECT published_at FROM items WHERE id = e.target_id), 0)
    GROUP BY e.target_id, coalesce(e.actor, '');

-- Drafts that an agent made and that no person has kept or published.
CREATE TABLE unread_drafts (
    target_id   TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    agent       TEXT NOT NULL,
    unread_from TEXT NOT NULL,            -- the change that made it
    at          INTEGER NOT NULL
) WITHOUT ROWID;
CREATE TRIGGER pages_deleted_authors AFTER DELETE ON pages
BEGIN
    DELETE FROM pending_authors WHERE target_id = OLD.id;
    DELETE FROM unread_drafts WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_authors AFTER DELETE ON items
BEGIN
    DELETE FROM pending_authors WHERE target_id = OLD.id;
    DELETE FROM unread_drafts WHERE target_id = OLD.id;
END;

-- What a change replaced beside the blocks: title, address and search settings
-- of a page that went back to what is live.
ALTER TABLE changes ADD COLUMN beside_json TEXT
    CHECK (beside_json IS NULL OR json_valid(beside_json));

-- The menu, header, footer and theme as they were. The document is stored as it
-- was written, whatever it holds.
CREATE TABLE appearance_versions (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    kind       TEXT NOT NULL CHECK (kind IN ('named', 'published', 'safety')),
    name       TEXT NOT NULL DEFAULT '',
    document   TEXT NOT NULL CHECK (json_valid(document)),
    author_id  TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX appearance_versions_idx
    ON appearance_versions (site_id, kind, created_at DESC, id DESC);

-- The published version a delivery tells about, while it can still be called
-- off (next_attempt_at).
ALTER TABLE webhook_deliveries ADD COLUMN held_for TEXT;
CREATE INDEX webhook_deliveries_held ON webhook_deliveries (held_for)
    WHERE held_for IS NOT NULL;
-- An automatic deploy waits until then, so that a publish can be taken back
-- before the host has it.
ALTER TABLE deploy_targets ADD COLUMN due_at INTEGER;
