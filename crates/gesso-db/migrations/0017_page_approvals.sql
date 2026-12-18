CREATE TABLE page_approvals (
    page_id TEXT PRIMARY KEY REFERENCES pages(id) ON DELETE CASCADE,
    status TEXT NOT NULL CHECK (status IN ('draft', 'in_review', 'changes_requested', 'approved')),
    revision TEXT NOT NULL,
    submitted_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    reviewed_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    note TEXT NOT NULL
);

-- Keep approval tied to the exact draft, including edits made by restore or import.
CREATE TRIGGER page_approvals_invalidate
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json, updated_at ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE page_approvals SET status = 'draft'
    WHERE page_id = NEW.id AND status IN ('approved', 'in_review');
    UPDATE page_schedules SET status = 'stale'
    WHERE page_id = NEW.id AND status = 'pending'
        AND EXISTS (SELECT 1 FROM page_approvals WHERE page_id = NEW.id);
END;

-- A deleted submitter cannot participate in the review. Keep the page enrolled.
CREATE TRIGGER page_approvals_submitter_removed
AFTER UPDATE OF submitted_by ON page_approvals
WHEN OLD.submitted_by IS NOT NULL AND NEW.submitted_by IS NULL AND NEW.status = 'in_review'
BEGIN
    UPDATE page_approvals SET status = 'draft' WHERE page_id = NEW.page_id;
END;
