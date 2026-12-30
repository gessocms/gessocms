-- Home shows a person their open drafts. It starts from what is not online, and
-- does not read every page for that. Items have `items_standing_idx`.
CREATE INDEX pages_not_online ON pages (id) WHERE deleted_at IS NULL AND published_at IS NULL;
