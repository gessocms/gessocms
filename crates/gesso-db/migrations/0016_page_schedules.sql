CREATE TABLE page_schedules (
    page_id TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    actor TEXT REFERENCES users(id) ON DELETE SET NULL,
    publish_at TEXT NOT NULL,
    due_at INTEGER NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'published', 'stale', 'failed'))
);

CREATE INDEX page_schedules_due ON page_schedules(due_at, page_id) WHERE status = 'pending';

-- Every draft write path shares this invariant, including restore and import.
CREATE TRIGGER page_schedules_stale
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE page_schedules SET status = 'stale'
    WHERE page_id = NEW.id AND status = 'pending';
END;
