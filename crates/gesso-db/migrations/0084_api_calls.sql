-- Calls to the API that carry an Idempotency-Key, for a day. The same call
-- again gets the answer of the first one and changes nothing.
CREATE TABLE api_calls (
    connection_id TEXT NOT NULL REFERENCES ai_connections (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    -- SHA-256 of method, address and body. Another call under the same name is
    -- a mistake of the program.
    request_hash BLOB NOT NULL,
    created_at INTEGER NOT NULL,
    -- NULL while it is being worked on, or if the server stopped meanwhile.
    status INTEGER,
    -- NULL as well when the answer was too long to keep.
    answer TEXT,
    PRIMARY KEY (connection_id, name)
) WITHOUT ROWID;

CREATE INDEX api_calls_age_idx ON api_calls (created_at);
