-- Whether an editor may change the design. Whoever edits or was invited to
-- before this existed keeps it; new invitations start without it.
ALTER TABLE users ADD COLUMN may_design INTEGER NOT NULL DEFAULT 0 CHECK (may_design IN (0, 1));
UPDATE users SET may_design = 1 WHERE role = 'editor';
ALTER TABLE invites ADD COLUMN may_design INTEGER NOT NULL DEFAULT 0 CHECK (may_design IN (0, 1));
UPDATE invites SET may_design = 1 WHERE role = 'editor';
