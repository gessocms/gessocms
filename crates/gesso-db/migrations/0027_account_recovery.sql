-- Account recovery and two-step sign-in.

-- One-time keys for choosing a new password, made by an owner for a member or
-- by `gesso reset-owner` on the server. Only the hash is stored.
CREATE TABLE password_resets (
    token_hash        BLOB PRIMARY KEY CHECK (length(token_hash) = 32),
    user_id           TEXT NOT NULL UNIQUE REFERENCES users(id) ON DELETE CASCADE,
    remove_two_factor INTEGER NOT NULL DEFAULT 0 CHECK (remove_two_factor IN (0, 1)),
    created_at        INTEGER NOT NULL,
    expires_at        INTEGER NOT NULL
);

-- Authenticator app of an account. The shared secret is encrypted with a key
-- derived from GESSO_SECRET. enabled_at is NULL until the first code was
-- entered. last_step is the newest time step used, so no code works twice.
CREATE TABLE two_factor (
    user_id    TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    nonce      BLOB NOT NULL CHECK (length(nonce) = 12),
    ciphertext BLOB NOT NULL CHECK (length(ciphertext) BETWEEN 17 AND 512),
    enabled_at INTEGER,
    last_step  INTEGER NOT NULL DEFAULT 0,
    created_at INTEGER NOT NULL
);

-- Unused recovery codes, as hashes. A code is deleted when it is used.
CREATE TABLE two_factor_codes (
    code_hash BLOB PRIMARY KEY CHECK (length(code_hash) = 32),
    user_id   TEXT NOT NULL REFERENCES two_factor(user_id) ON DELETE CASCADE
);
CREATE INDEX two_factor_codes_user ON two_factor_codes(user_id);

-- 1 when the session was started with a passkey, or with a password and a
-- second step. Roles that require two-step sign-in accept only those.
ALTER TABLE sessions ADD COLUMN strong INTEGER NOT NULL DEFAULT 0 CHECK (strong IN (0, 1));

-- Sessions of accounts without a password can only come from a passkey.
UPDATE sessions SET strong = 1 WHERE user_id NOT IN (SELECT user_id FROM passwords);
