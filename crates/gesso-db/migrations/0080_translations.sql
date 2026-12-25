-- Pages, items, shared parts and page designs that say the same in several
-- languages. A site with one language has no rows here.
CREATE TABLE translations (
    target_id   TEXT PRIMARY KEY NOT NULL,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    site_id     TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    group_id    TEXT NOT NULL,              -- the same for all that belong together
    lang        TEXT NOT NULL,
    original_id TEXT,                       -- what it was translated from; NULL for the first
    seen_json   TEXT NOT NULL DEFAULT '{}'  -- a print of each text of the original, as it
                CHECK (json_valid(seen_json)), -- was when somebody translated it
    UNIQUE (group_id, lang)
) WITHOUT ROWID;
CREATE INDEX translations_site_idx ON translations (site_id, lang);
CREATE INDEX translations_original_idx ON translations (original_id)
    WHERE original_id IS NOT NULL;

-- What is left of a group stays one, also without its original.
CREATE TRIGGER pages_delete_translations AFTER DELETE ON pages BEGIN
    DELETE FROM translations WHERE target_id = old.id;
    UPDATE translations SET original_id = NULL WHERE original_id = old.id;
END;
CREATE TRIGGER items_delete_translations AFTER DELETE ON items BEGIN
    DELETE FROM translations WHERE target_id = old.id;
    UPDATE translations SET original_id = NULL WHERE original_id = old.id;
END;
