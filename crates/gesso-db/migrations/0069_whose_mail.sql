-- A mail that waits belongs to a member and to what it tells about, and goes
-- away with either. `notice_id` is the entry in the bell that says the same.
-- Mails about an account have neither, only their member.
ALTER TABLE mail_outbox ADD COLUMN notice_id TEXT
    REFERENCES editorial_notifications(id) ON DELETE CASCADE;
ALTER TABLE mail_outbox ADD COLUMN form_id TEXT REFERENCES forms(id) ON DELETE CASCADE;

DROP INDEX mail_outbox_member;
-- Every mail so far was for a member, known by the address.
UPDATE mail_outbox SET member_id = (SELECT id FROM users WHERE email = recipient)
    WHERE member_id IS NULL AND after_message IS NULL;
DELETE FROM mail_outbox WHERE member_id IS NULL;

-- One that waits for what guests write is the only one of its kind.
CREATE UNIQUE INDEX mail_outbox_guests ON mail_outbox (site_id, member_id)
    WHERE after_message IS NOT NULL AND status = 'pending';
CREATE INDEX mail_outbox_member ON mail_outbox (member_id);
CREATE INDEX mail_outbox_notice ON mail_outbox (notice_id) WHERE notice_id IS NOT NULL;
CREATE INDEX mail_outbox_form ON mail_outbox (form_id) WHERE form_id IS NOT NULL;
