-- Other installations of Gesso that this team looks after, such as those of
-- the clients of an agency. Empty on a site that does not use it.
CREATE TABLE installations (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    -- The origin of its editor, without a slash at the end.
    url         TEXT NOT NULL UNIQUE,
    -- An API key made there that can only read how the site is, sealed.
    nonce       BLOB,
    ciphertext  BLOB,
    -- What it shows when it asks who is there. Only the hash is kept. NULL
    -- when people do not sign in there from here.
    client_hash BLOB,
    created_at  INTEGER NOT NULL
);

-- Who of the team may see it, and sign in there when that is on.
CREATE TABLE installation_people (
    installation_id TEXT NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    user_id         TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (installation_id, user_id)
) WITHOUT ROWID;
CREATE INDEX installation_people_user ON installation_people (user_id);

-- Answers on their way, each good for one question within a minute.
CREATE TABLE installation_codes (
    code_hash       BLOB PRIMARY KEY,
    installation_id TEXT NOT NULL REFERENCES installations(id) ON DELETE CASCADE,
    user_id         TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    challenge       TEXT NOT NULL,
    -- What the other side wrote into its question, for the signed answer.
    question        TEXT NOT NULL,
    strong          INTEGER NOT NULL CHECK (strong IN (0, 1)),
    expires_at      INTEGER NOT NULL
) WITHOUT ROWID;

-- What answers are signed with. One row, and none while nobody signs in there
-- from here.
CREATE TABLE installation_key (
    id         TEXT PRIMARY KEY CHECK (id = 'main'),
    public     TEXT NOT NULL,
    nonce      BLOB NOT NULL,
    ciphertext BLOB NOT NULL
);
