-- Separate public invite identifiers from the secret link and its digest.
ALTER TABLE invites ADD COLUMN public_id TEXT;
UPDATE invites SET public_id = lower(hex(randomblob(16)));
CREATE UNIQUE INDEX invites_public_id ON invites(public_id);
CREATE TRIGGER invites_assign_id AFTER INSERT ON invites
WHEN NEW.public_id IS NULL
BEGIN
    UPDATE invites SET public_id = lower(hex(randomblob(16))) WHERE token_hash = NEW.token_hash;
END;
CREATE INDEX invites_recent ON invites(created_at DESC, public_id DESC);
CREATE INDEX pages_recent ON pages(updated_at DESC, id DESC);
CREATE INDEX audit_page_history ON audit_log(subject, id DESC);
