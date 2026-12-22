-- Every draft write gets a number, so an editor can say which state an edit was
-- made on, and a log of what each write touched, so edits by two people to
-- different parts of a page can be combined (see gesso_core::merge).
ALTER TABLE pages ADD COLUMN revision INTEGER NOT NULL DEFAULT 1;

CREATE TABLE page_edits (
    page_id   TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    revision  INTEGER NOT NULL,           -- the draft revision this write produced
    at        INTEGER NOT NULL,
    actor     TEXT,                       -- user id, like audit_log.actor
    client    TEXT,                       -- editor tab that made the write
    batch     TEXT,                       -- client-chosen id; a resend is recognised by it
    change_id TEXT,                       -- row in `changes`, when there is one
    touched   TEXT,                       -- gesso_core::merge::Touched; NULL = unknown
    PRIMARY KEY (page_id, revision)
) WITHOUT ROWID;
CREATE UNIQUE INDEX page_edits_batch ON page_edits(page_id, batch) WHERE batch IS NOT NULL;

-- Counted here, not in code, so no write path can forget it. The writer then
-- fills in who and what; a row left bare counts as "touched everything".
CREATE TRIGGER pages_revision
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE pages SET revision = OLD.revision + 1 WHERE id = NEW.id;
    INSERT INTO page_edits (page_id, revision, at)
    VALUES (NEW.id, OLD.revision + 1, NEW.updated_at);
    DELETE FROM page_edits WHERE page_id = NEW.id AND revision <= OLD.revision - 499;
END;
