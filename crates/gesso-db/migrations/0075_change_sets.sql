-- What an app or a model suggests in one go: edits of several pages and items,
-- drafts it made, and anything else that waits for a person. The edits of one
-- page are a row of `changes`; everything else is a row of `change_parts`.
CREATE TABLE change_sets (
    id            TEXT PRIMARY KEY,         -- ch_ and a few letters: apps repeat it
    site_id       TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    user_id       TEXT REFERENCES users (id) ON DELETE SET NULL, -- for whom
    connection_id TEXT,                     -- NULL for the AI of the editor
    app           TEXT NOT NULL,            -- what people call it
    note          TEXT NOT NULL DEFAULT '', -- one sentence for whoever decides
    -- Follows what happens to its parts, see the triggers. An open one whose
    -- time is over counts as expired: see gesso_db::change_sets.
    state         TEXT NOT NULL DEFAULT 'open' CHECK (state IN
        ('open', 'kept', 'partly_kept', 'discarded', 'published', 'expired')),
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL
);
CREATE INDEX change_sets_open_idx ON change_sets (site_id, expires_at) WHERE state = 'open';
CREATE INDEX change_sets_connection_idx ON change_sets (connection_id, created_at)
    WHERE connection_id IS NOT NULL;
CREATE INDEX change_sets_site_idx ON change_sets (site_id, created_at);

ALTER TABLE changes ADD COLUMN set_id TEXT;
CREATE INDEX changes_set_idx ON changes (set_id) WHERE set_id IS NOT NULL;

CREATE TABLE change_parts (
    id           TEXT PRIMARY KEY,
    set_id       TEXT NOT NULL REFERENCES change_sets (id) ON DELETE CASCADE,
    -- 'draft', 'field', 'trash', 'alt', or whatever else a tool brings.
    kind         TEXT NOT NULL,
    subject_kind TEXT NOT NULL,             -- 'page', 'item', 'media', 'site'
    subject      TEXT NOT NULL,             -- its id
    name         TEXT NOT NULL DEFAULT '',  -- which value of it
    before_json  TEXT NOT NULL DEFAULT 'null' CHECK (json_valid(before_json)),
    after_json   TEXT NOT NULL DEFAULT 'null' CHECK (json_valid(after_json)),
    -- Of a draft: what the app wrote last. A later one is a person's.
    revision     INTEGER,
    status       TEXT NOT NULL DEFAULT 'proposed'
        CHECK (status IN ('proposed', 'kept', 'undone')),
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    UNIQUE (set_id, kind, subject, name)
);
CREATE INDEX change_parts_subject_idx ON change_parts (subject) WHERE status = 'proposed';

-- What people answered. The app reads it and improves the same change.
CREATE TABLE change_replies (
    id         TEXT PRIMARY KEY,
    set_id     TEXT NOT NULL REFERENCES change_sets (id) ON DELETE CASCADE,
    user_id    TEXT REFERENCES users (id) ON DELETE SET NULL,
    body       TEXT NOT NULL,
    created_at INTEGER NOT NULL
);
CREATE INDEX change_replies_set_idx ON change_replies (set_id, created_at);

-- The state of a change follows what was decided about its parts.
CREATE TRIGGER changes_decided AFTER UPDATE OF status ON changes
WHEN NEW.set_id IS NOT NULL AND OLD.status IS NOT NEW.status
BEGIN
    UPDATE change_sets SET updated_at = NEW.updated_at WHERE id = NEW.set_id;
END;
-- The page is gone for good, and with it what was suggested for it.
CREATE TRIGGER changes_gone AFTER DELETE ON changes
WHEN OLD.set_id IS NOT NULL AND OLD.status = 'proposed'
BEGIN
    UPDATE change_sets SET updated_at = updated_at WHERE id = OLD.set_id;
END;
CREATE TRIGGER change_parts_decided AFTER UPDATE OF status ON change_parts
WHEN OLD.status IS NOT NEW.status
BEGIN
    UPDATE change_sets SET updated_at = NEW.updated_at WHERE id = NEW.set_id;
END;
CREATE TRIGGER change_sets_state AFTER UPDATE OF updated_at ON change_sets
WHEN NEW.state NOT IN ('published', 'expired')
BEGIN
    UPDATE change_sets SET state = CASE
        WHEN EXISTS (SELECT 1 FROM changes WHERE set_id = NEW.id AND status = 'proposed')
          OR EXISTS (SELECT 1 FROM change_parts WHERE set_id = NEW.id AND status = 'proposed')
            THEN 'open'
        WHEN NOT EXISTS (SELECT 1 FROM changes WHERE set_id = NEW.id AND status = 'kept')
         AND NOT EXISTS (SELECT 1 FROM change_parts WHERE set_id = NEW.id AND status = 'kept')
            THEN 'discarded'
        WHEN NOT EXISTS (SELECT 1 FROM changes WHERE set_id = NEW.id AND status = 'undone')
         AND NOT EXISTS (SELECT 1 FROM change_parts WHERE set_id = NEW.id AND status = 'undone')
            THEN 'kept'
        ELSE 'partly_kept' END
    WHERE id = NEW.id;
END;
