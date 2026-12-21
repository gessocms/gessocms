-- Per-form anti-spam, notification, and submission-cap settings.
-- Secrets stored here are write-only in the editor API and never logged.
ALTER TABLE forms ADD COLUMN settings TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(settings) AND json_type(settings) = 'object');
