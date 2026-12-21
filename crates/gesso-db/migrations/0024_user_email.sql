-- Email is the default sign-in identifier. Passkey-only rows stay NULL.
ALTER TABLE users ADD COLUMN email TEXT COLLATE NOCASE;
CREATE UNIQUE INDEX IF NOT EXISTS users_email ON users(email);
