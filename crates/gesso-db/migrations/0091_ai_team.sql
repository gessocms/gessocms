-- One AI key that an owner shares with chosen roles. A person's own key comes
-- first, and what goes over this one is counted by person and month.
CREATE TABLE ai_team (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    provider TEXT NOT NULL,
    model TEXT NOT NULL,
    base_url TEXT,
    nonce BLOB,
    ciphertext BLOB,
    hint TEXT NOT NULL,
    is_on INTEGER NOT NULL DEFAULT 0 CHECK (is_on IN (0, 1)),
    -- JSON: names of the roles that every site has, and ids of its own ones.
    roles TEXT NOT NULL DEFAULT '[]',
    -- Questions a month, for one person and for everybody together.
    each_month INTEGER NOT NULL CHECK (each_month > 0),
    all_month INTEGER NOT NULL CHECK (all_month > 0),
    updated_at INTEGER NOT NULL
) STRICT;

-- Stays when somebody leaves: the limit for everybody counts it all.
CREATE TABLE ai_team_use (
    month TEXT NOT NULL,
    user_id TEXT NOT NULL,
    asked INTEGER NOT NULL DEFAULT 0,
    read INTEGER NOT NULL DEFAULT 0,
    written INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (month, user_id)
) STRICT, WITHOUT ROWID;
