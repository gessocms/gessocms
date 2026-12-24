-- What a webhook sends: JSON for programs, or a message for a chat room.
ALTER TABLE webhooks ADD COLUMN format TEXT NOT NULL DEFAULT 'gesso'
    CHECK (format IN ('gesso', 'slack', 'discord'));
