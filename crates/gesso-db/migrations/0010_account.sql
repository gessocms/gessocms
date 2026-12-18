-- Keep the unique sign-in name and WebAuthn user handle stable.
ALTER TABLE users ADD COLUMN display_name TEXT;
ALTER TABLE passkeys ADD COLUMN label TEXT NOT NULL DEFAULT 'Original passkey';
ALTER TABLE sessions ADD COLUMN device TEXT NOT NULL DEFAULT 'Browser';
ALTER TABLE sessions ADD COLUMN session_id TEXT;
UPDATE sessions SET session_id = lower(hex(randomblob(16)));
CREATE UNIQUE INDEX sessions_public_id ON sessions(session_id);
CREATE TRIGGER sessions_assign_id AFTER INSERT ON sessions
WHEN NEW.session_id IS NULL
BEGIN
    UPDATE sessions SET session_id = lower(hex(randomblob(16))) WHERE token_hash = NEW.token_hash;
END;
