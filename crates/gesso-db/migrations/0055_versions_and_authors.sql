-- A version is kept because somebody named it, because it went online, or as a
-- safety copy before something replaced a draft. Each kind has its own limit.
ALTER TABLE versions ADD COLUMN kind TEXT NOT NULL DEFAULT 'named'
    CHECK (kind IN ('named', 'published', 'safety'));
-- Whose text it holds that was not online before: of a published version, who
-- went online with it.
ALTER TABLE versions ADD COLUMN authors_json TEXT
    CHECK (authors_json IS NULL OR json_valid(authors_json));
-- Of a published version: when visitors first saw it (published_at).
ALTER TABLE versions ADD COLUMN live_at INTEGER;
UPDATE versions SET kind = 'published', live_at = created_at
    WHERE target_kind = 'item' AND name = '';
UPDATE versions SET kind = 'safety'
    WHERE target_kind = 'item' AND name IN ('Before a bulk change', 'Before a restore');
CREATE INDEX versions_kind_idx ON versions (target_id, kind, created_at DESC, id DESC);

-- Who wrote what a draft says, place by place, also what it said before. The
-- authors belong to the text: whatever brings it back brings them back too.
CREATE TABLE text_authors (
    target_id TEXT NOT NULL,
    node      TEXT NOT NULL,             -- '' for the page or item itself
    field     TEXT NOT NULL,             -- '$made': who made the draft, '$rest': of all else
    text      INTEGER NOT NULL,          -- hash of what it says, 0 for nothing
    who_json  TEXT NOT NULL CHECK (json_valid(who_json)),
    revision  INTEGER NOT NULL,          -- the draft that said it last
    seen      INTEGER NOT NULL DEFAULT 0, -- written before the last publish
    PRIMARY KEY (target_id, node, field, text)
) WITHOUT ROWID;
CREATE INDEX text_authors_text ON text_authors (text) WHERE seen = 0;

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
    DELETE FROM text_authors WHERE target_id = OLD.id;
    DELETE FROM unread_drafts WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_authors AFTER DELETE ON items
BEGIN
    DELETE FROM text_authors WHERE target_id = OLD.id;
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
