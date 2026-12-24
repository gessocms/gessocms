-- What a suggestion was made on. It can wait much longer than the log of
-- revisions reaches back, and is compared with the draft when somebody keeps it.
ALTER TABLE changes ADD COLUMN base_revision INTEGER;
-- gesso_core::suggest::Around: what stood next to the blocks it adds or moves.
-- NULL for a suggestion from before this.
ALTER TABLE changes ADD COLUMN around_json TEXT
    CHECK (around_json IS NULL OR json_valid(around_json));
UPDATE changes SET base_revision = (SELECT max(revision) FROM edits
        WHERE edits.target_id = changes.target_id AND edits.at <= changes.created_at)
    WHERE status = 'proposed';
