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

-- People an owner removed. They do not get a new account until an owner lets
-- them in again.
CREATE TABLE sso_removed (
    id          TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    issuer      TEXT NOT NULL,
    subject     TEXT NOT NULL,
    name        TEXT NOT NULL,
    email       TEXT,
    removed_at  INTEGER NOT NULL,
    UNIQUE (issuer, subject)
);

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
