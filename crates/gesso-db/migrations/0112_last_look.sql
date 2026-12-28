-- What a draft said when a reviewer asked for changes last, and what they asked
-- for. The next round shows what is new since. An approval, or going online,
-- ends it.
CREATE TABLE looked_drafts (
    target_id     TEXT PRIMARY KEY,
    snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
    by            TEXT REFERENCES users(id) ON DELETE SET NULL,
    note          TEXT NOT NULL,
    at            INTEGER NOT NULL
);
CREATE INDEX looked_drafts_by ON looked_drafts (by);
CREATE TRIGGER pages_deleted_looked AFTER DELETE ON pages
BEGIN
    DELETE FROM looked_drafts WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_looked AFTER DELETE ON items
BEGIN
    DELETE FROM looked_drafts WHERE target_id = OLD.id;
END;
