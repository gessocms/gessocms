-- Who made a link to a new password, so that it ends when they are no owner any
-- more. Empty for one that `gesso reset-owner` made on the server.
--
-- The links that are out get their maker from the audit log. Those whose maker
-- is no owner by now would not be there any more.
DELETE FROM password_resets WHERE EXISTS (
    SELECT 1 FROM audit_log a WHERE a.id = (
        SELECT max(id) FROM audit_log
        WHERE subject = password_resets.user_id AND event = 'reset_link_created')
    AND a.actor IS NOT NULL
    AND a.actor NOT IN (SELECT id FROM users WHERE role = 'owner'));
ALTER TABLE password_resets ADD COLUMN created_by TEXT REFERENCES users(id) ON DELETE CASCADE;
UPDATE password_resets SET created_by = (
    SELECT actor FROM audit_log
    WHERE subject = password_resets.user_id AND event = 'reset_link_created'
    ORDER BY id DESC LIMIT 1);
