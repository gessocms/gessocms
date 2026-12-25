-- What the AI of the editor used with a person's own key, month by month. The
-- provider charges by it, so the person can see it.
CREATE TABLE ai_use (
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    month   TEXT NOT NULL,                  -- 2026-12, in UTC
    asked   INTEGER NOT NULL DEFAULT 0,     -- requests to the provider
    read    INTEGER NOT NULL DEFAULT 0,     -- tokens the model read
    written INTEGER NOT NULL DEFAULT 0,     -- and wrote
    PRIMARY KEY (user_id, month)
) WITHOUT ROWID;
