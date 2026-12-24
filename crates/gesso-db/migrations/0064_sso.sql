-- Sign-in with an identity provider (OpenID Connect). At most one row.
CREATE TABLE sso (
    id          TEXT PRIMARY KEY CHECK (id = 'main'),
    label       TEXT NOT NULL,
    issuer      TEXT NOT NULL,
    client_id   TEXT NOT NULL,
    -- The client secret, sealed. Empty for a client without one.
    nonce       BLOB,
    ciphertext  BLOB,
    -- The provider's own description, and when it was last read.
    metadata    TEXT NOT NULL CHECK (json_valid(metadata)),
    checked_at  INTEGER NOT NULL,
    rules       TEXT NOT NULL CHECK (json_valid(rules)),
    -- Counts changes of the provider or the client. A sign-in that began
    -- before one does not end after it.
    revision    INTEGER NOT NULL DEFAULT 1,
    -- When an owner last came in this way, with this provider and client.
    proven_at   INTEGER,
    required    INTEGER NOT NULL DEFAULT 0 CHECK (required IN (0, 1)),
    updated_at  INTEGER NOT NULL
);

-- Who somebody is at a provider. Never looked up by address.
CREATE TABLE sso_identities (
    issuer      TEXT NOT NULL,
    subject     TEXT NOT NULL,
    user_id     TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    email       TEXT,
    -- The role came from a group, and goes with it.
    by_group    INTEGER NOT NULL DEFAULT 0 CHECK (by_group IN (0, 1)),
    created_at  INTEGER NOT NULL,
    used_at     INTEGER,
    PRIMARY KEY (issuer, subject),
    UNIQUE (user_id, issuer)
);

-- People an owner removed. The provider gives them no new account until an
-- owner lets them in again, which deletes all there is about them here.
CREATE TABLE removed_people (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    email       TEXT,
    removed_at  INTEGER NOT NULL
);

-- What a person is recognised by: an ID at a provider, or an email address,
-- which has no `issuer`. For a member only what the account does not say any
-- more, such as a provider they disconnected.
CREATE TABLE sso_traces (
    user_id     TEXT REFERENCES users(id) ON DELETE CASCADE,
    removed_id  TEXT REFERENCES removed_people(id) ON DELETE CASCADE,
    issuer      TEXT NOT NULL DEFAULT '',
    value       TEXT NOT NULL,
    CHECK ((user_id IS NULL) <> (removed_id IS NULL)),
    UNIQUE (user_id, issuer, value),
    UNIQUE (removed_id, issuer, value)
);
CREATE INDEX sso_traces_value ON sso_traces(issuer, value);

-- Owners who can always sign in with their password or passkey.
CREATE TABLE sso_exempt (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE
);

-- Sign-ins that are on their way to the provider and back. `proof` is the
-- hash of the invitation, the reset link or the session it belongs to.
CREATE TABLE sso_attempts (
    state_hash   BLOB PRIMARY KEY CHECK (length(state_hash) = 32),
    browser_hash BLOB NOT NULL CHECK (length(browser_hash) = 32),
    revision     INTEGER NOT NULL,
    purpose      TEXT NOT NULL CHECK (purpose IN ('login', 'invite', 'link', 'reset')),
    user_id      TEXT REFERENCES users(id) ON DELETE CASCADE,
    proof        BLOB,
    -- Who left, for limits: an address, or a browser or link that is known.
    caller       TEXT NOT NULL,
    expires_at   INTEGER NOT NULL
);
CREATE INDEX sso_attempts_expiry ON sso_attempts(expires_at);
