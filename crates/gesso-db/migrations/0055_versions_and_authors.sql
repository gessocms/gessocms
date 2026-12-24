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
-- Of a published version: the one it took the place of. Without it there is
-- nothing to put back: it was the first, or the page was not online before.
ALTER TABLE versions ADD COLUMN replaced TEXT;
-- The plan that ended when this version went online early.
ALTER TABLE versions ADD COLUMN plan_json TEXT
    CHECK (plan_json IS NULL OR json_valid(plan_json));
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
    seen      INTEGER NOT NULL DEFAULT 0, -- visitors saw it, and it did not come back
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

-- A plan puts online what was planned, not what the draft says by then. So an
-- edit does not end it any more: see gesso_db::schedules.
ALTER TABLE schedules ADD COLUMN snapshot_json TEXT
    CHECK (snapshot_json IS NULL OR json_valid(snapshot_json));
ALTER TABLE schedules ADD COLUMN authors_json TEXT
    CHECK (authors_json IS NULL OR json_valid(authors_json));
-- Somebody had agreed to exactly this text when it was planned.
ALTER TABLE schedules ADD COLUMN approved INTEGER NOT NULL DEFAULT 0;
UPDATE schedules SET
    snapshot_json = coalesce(
        (SELECT json_object('title', title, 'slug', slug, 'tree', json(tree_json),
                            'seo', json(seo_json)) FROM pages WHERE id = target_id),
        (SELECT json_object('slug', slug, 'data', json(data_json), 'seo', json(seo_json))
         FROM items WHERE id = target_id)),
    approved = EXISTS (SELECT 1 FROM approvals a
                       WHERE a.target_id = schedules.target_id AND a.status = 'approved')
WHERE status = 'pending';
DROP TRIGGER pages_revision;
DROP TRIGGER items_revision;
DROP TRIGGER pages_unapprove;
DROP TRIGGER items_unapprove;
CREATE TRIGGER pages_revision
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE pages SET revision = OLD.revision + 1 WHERE id = NEW.id;
    INSERT INTO edits (target_kind, target_id, revision, at)
    VALUES ('page', NEW.id, OLD.revision + 1, NEW.updated_at);
    DELETE FROM edits WHERE target_id = NEW.id AND revision <= OLD.revision - 499;
END;
CREATE TRIGGER items_revision
AFTER UPDATE OF collection_id, slug, data_json, seo_json ON items
WHEN OLD.collection_id IS NOT NEW.collection_id OR OLD.slug IS NOT NEW.slug
     OR OLD.data_json IS NOT NEW.data_json OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE items SET revision = OLD.revision + 1 WHERE id = NEW.id;
    INSERT INTO edits (target_kind, target_id, revision, at)
    VALUES ('item', NEW.id, OLD.revision + 1, NEW.updated_at);
    DELETE FROM edits WHERE target_id = NEW.id AND revision <= OLD.revision - 499;
END;
CREATE TRIGGER pages_unapprove
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json, updated_at ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE approvals SET status = 'draft'
    WHERE target_id = NEW.id AND status IN ('approved', 'in_review');
END;
CREATE TRIGGER items_unapprove
AFTER UPDATE OF collection_id, slug, data_json, seo_json, updated_at ON items
WHEN OLD.collection_id IS NOT NEW.collection_id OR OLD.slug IS NOT NEW.slug
     OR OLD.data_json IS NOT NEW.data_json OR OLD.seo_json IS NOT NEW.seo_json
     OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE approvals SET status = 'draft'
    WHERE target_id = NEW.id AND status IN ('approved', 'in_review');
END;

-- Dates of imported items that were only a day at the source. They are stored as
-- the moment this day begins on the site, so they move with its time zone.
CREATE TABLE whole_days (
    item_id  TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    field_id TEXT NOT NULL,              -- '' for the publication date
    day      TEXT NOT NULL,              -- YYYY-MM-DD
    at       INTEGER NOT NULL,           -- the moment that stands for it
    PRIMARY KEY (item_id, field_id)
) WITHOUT ROWID;
-- 0: from before this, when a day looked like a moment.
ALTER TABLE import_jobs ADD COLUMN knows_days INTEGER NOT NULL DEFAULT 0;
