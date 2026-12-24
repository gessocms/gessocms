-- Apps that work on a site for a person, such as Claude or ChatGPT. One row is
-- one connection: ending it is deleting it. Only SHA-256 hashes of what an app
-- shows are stored, never the values.
CREATE TABLE ai_connections (
    id TEXT PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    -- `app` signed in through the browser, `key` was made by hand.
    kind TEXT NOT NULL CHECK (kind IN ('app', 'key')),
    name TEXT NOT NULL,
    -- Address of the document in which the app describes itself, and the host
    -- the browser went back to. Empty for keys.
    client_id TEXT NOT NULL DEFAULT '',
    host TEXT NOT NULL DEFAULT '',
    level TEXT NOT NULL CHECK (level IN ('look', 'suggest', 'publish')),
    -- The person had a second step when they agreed.
    strong INTEGER NOT NULL DEFAULT 0,
    token_hash BLOB NOT NULL UNIQUE,
    -- When that token ends. Never for a key without an end.
    expires_at INTEGER,
    -- The token before it, which works for a moment after a renewal.
    old_token_hash BLOB,
    -- The part all renewal tokens of a connection share. An older one shown
    -- again ends the connection.
    family TEXT UNIQUE,
    refresh_hash BLOB,
    old_refresh_hash BLOB,
    rotation_key BLOB,
    rotated_at INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER,
    -- Calls in the minute and in the day (UTC) they belong to.
    minute INTEGER NOT NULL DEFAULT 0,
    minute_calls INTEGER NOT NULL DEFAULT 0,
    day INTEGER NOT NULL DEFAULT 0,
    day_calls INTEGER NOT NULL DEFAULT 0,
    -- When the person saw the notice about it.
    noticed_at INTEGER
);

CREATE INDEX ai_connections_user_idx ON ai_connections (user_id, created_at);
CREATE INDEX ai_connections_site_idx ON ai_connections (site_id);
CREATE UNIQUE INDEX ai_connections_old_token_idx ON ai_connections (old_token_hash)
    WHERE old_token_hash IS NOT NULL;

-- What a person agreed to, for the minutes until the app picks it up. A used
-- code stays until it ends, so that showing it again can end the connection.
CREATE TABLE ai_codes (
    code_hash BLOB PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    client_id TEXT NOT NULL,
    host TEXT NOT NULL,
    redirect_uri TEXT NOT NULL,
    challenge TEXT NOT NULL,
    level TEXT NOT NULL CHECK (level IN ('look', 'suggest', 'publish')),
    strong INTEGER NOT NULL,
    -- The connections this person already has with the app end with the new one.
    replaces INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    connection_id TEXT
);

CREATE INDEX ai_codes_user_idx ON ai_codes (user_id);
CREATE INDEX ai_codes_site_idx ON ai_codes (site_id);
