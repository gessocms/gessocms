-- When a person last used a session, how it was started and in which browser.
-- An empty `seen_at` means: not since it was started.
ALTER TABLE sessions ADD COLUMN seen_at INTEGER;
ALTER TABLE sessions ADD COLUMN method TEXT NOT NULL DEFAULT '';
UPDATE sessions SET seen_at = CAST(strftime('%s', 'now') AS INTEGER) * 1000;

-- Browsers an account has signed in with. Each holds a random key in a cookie,
-- of which this is the hash. `open` until the person said that it was them.
CREATE TABLE browsers (
    id        TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    key_hash  BLOB NOT NULL CHECK (length(key_hash) = 32),
    label     TEXT NOT NULL,
    first_at  INTEGER NOT NULL,
    last_at   INTEGER NOT NULL,
    open      INTEGER NOT NULL DEFAULT 0 CHECK (open IN (0, 1)),
    UNIQUE (user_id, key_hash)
);
CREATE INDEX browsers_key ON browsers(key_hash);
ALTER TABLE sessions ADD COLUMN browser_id TEXT REFERENCES browsers(id) ON DELETE SET NULL;
CREATE INDEX sessions_browser ON sessions(browser_id) WHERE browser_id IS NOT NULL;
