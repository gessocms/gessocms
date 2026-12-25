-- Somebody an owner lets in for a limited time, to help. They get an account
-- of their own, which stops working at `visits_until` and is deleted after it.
ALTER TABLE users ADD COLUMN visits_until INTEGER;

-- What is left of a visit when the account is gone, so that the activity log
-- still knows who it was. No foreign key on user_id for that reason.
CREATE TABLE support_visits (
    id         TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    name       TEXT NOT NULL,
    reason     TEXT NOT NULL,
    level      TEXT NOT NULL CHECK (level IN ('look', 'change')),
    -- SHA-256 of the link, until somebody used it.
    token_hash BLOB UNIQUE,
    made_by    TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at INTEGER NOT NULL,
    until      INTEGER NOT NULL,
    opened_at  INTEGER,
    user_id    TEXT UNIQUE,
    ended_at   INTEGER
);
