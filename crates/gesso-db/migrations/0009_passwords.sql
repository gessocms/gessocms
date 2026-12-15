-- Password access is opt-in. Existing passkey-only accounts need no backfill.
CREATE TABLE passwords (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    password_hash TEXT NOT NULL,
    recovery_hash BLOB NOT NULL UNIQUE CHECK(length(recovery_hash) = 32)
);
