-- Home shows a person their open drafts. It starts from what is not online on the
-- site, and does not read every page for that. Items have `items_state_idx`.
CREATE INDEX pages_not_online ON pages (site_id, id)
    WHERE deleted_at IS NULL AND published_at IS NULL;
