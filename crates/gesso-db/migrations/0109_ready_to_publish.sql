-- Approved, and not online since: it waits for whoever may publish. Where every
-- change needs an approval, all pages and items keep one for ever, so what
-- waits has a mark and an index of its own.
ALTER TABLE approvals ADD COLUMN ready INTEGER NOT NULL DEFAULT 0;
CREATE INDEX approvals_ready ON approvals (target_id) WHERE ready = 1;

UPDATE approvals SET ready = 1 WHERE status = 'approved' AND target_id IN (
    SELECT id FROM pages WHERE published_at IS NULL
    UNION ALL SELECT id FROM items WHERE published_at IS NULL
    UNION ALL SELECT id FROM pages WHERE deleted_at IS NULL
        AND (published_at IS NOT NULL AND updated_at >= published_at
             AND (slug, title, seo_json, tree_json) IS NOT
                 (published_slug, published_title, published_seo_json, published_tree_json))
    UNION ALL SELECT id FROM items WHERE deleted_at IS NULL
        AND (published_at IS NOT NULL AND updated_at >= published_at
             AND (slug, seo_json, data_json) IS NOT
                 (published_slug, published_seo_json, published_data_json)));

CREATE TRIGGER approvals_ready_made AFTER INSERT ON approvals WHEN NEW.status = 'approved'
BEGIN
    UPDATE approvals SET ready = 1 WHERE target_id = NEW.target_id;
END;
CREATE TRIGGER approvals_ready_changed AFTER UPDATE OF status ON approvals
WHEN NEW.ready <> (NEW.status = 'approved')
BEGIN
    UPDATE approvals SET ready = (NEW.status = 'approved') WHERE target_id = NEW.target_id;
END;
CREATE TRIGGER approvals_ready_page_online AFTER UPDATE OF published_at ON pages
WHEN NEW.published_at IS NOT NULL
BEGIN
    UPDATE approvals SET ready = 0 WHERE target_id = NEW.id AND ready = 1;
END;
CREATE TRIGGER approvals_ready_item_online AFTER UPDATE OF published_at ON items
WHEN NEW.published_at IS NOT NULL
BEGIN
    UPDATE approvals SET ready = 0 WHERE target_id = NEW.id AND ready = 1;
END;
