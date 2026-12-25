-- Mail for the whole server, set by whoever runs it. A site without settings of
-- its own uses it; one that was switched off stays off until its owner says so.
ALTER TABLE site_mail ADD COLUMN from_server INTEGER NOT NULL DEFAULT 0
    CHECK (from_server IN (0, 1));

-- The sites that can send mail, in one way or the other. `server_mail` is
-- written at every start and says whether this server has mail settings.
CREATE VIEW sites_with_mail AS
    SELECT s.id AS site_id FROM sites s LEFT JOIN site_mail m ON m.site_id = s.id
    WHERE m.enabled = 1
       OR (COALESCE(m.from_server, 1) = 1
           AND EXISTS (SELECT 1 FROM meta WHERE key = 'server_mail'));

-- Links to a new password that were sent by mail. Several can work at once, so
-- that somebody who asks for the address of another person ends nothing.
CREATE TABLE reset_mails (
    token_hash BLOB PRIMARY KEY CHECK (length(token_hash) = 32),
    user_id    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL
) WITHOUT ROWID;
CREATE INDEX reset_mails_user ON reset_mails (user_id, created_at);

-- They went to an address, and gave a way past a password. Neither may have
-- changed since, whoever changed it and however.
CREATE TRIGGER reset_mails_address AFTER UPDATE OF email ON users
WHEN old.email IS NOT new.email
BEGIN DELETE FROM reset_mails WHERE user_id = new.id; END;
CREATE TRIGGER reset_mails_set AFTER INSERT ON passwords
BEGIN DELETE FROM reset_mails WHERE user_id = new.user_id; END;
CREATE TRIGGER reset_mails_changed AFTER UPDATE ON passwords
BEGIN DELETE FROM reset_mails WHERE user_id = new.user_id; END;
CREATE TRIGGER reset_mails_off AFTER DELETE ON passwords
BEGIN DELETE FROM reset_mails WHERE user_id = old.user_id; END;

-- A mail with such a link. Its text is written when it goes out: the link is
-- never in the database, and in no backup.
ALTER TABLE mail_outbox ADD COLUMN reset INTEGER NOT NULL DEFAULT 0 CHECK (reset IN (0, 1));
CREATE UNIQUE INDEX mail_outbox_reset ON mail_outbox (member_id)
    WHERE reset = 1 AND status = 'pending';
