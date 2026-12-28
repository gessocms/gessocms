-- Several open invitations of one role look the same. Whoever makes one can say
-- whom it is for. Only the team reads it, never the person who gets the link.
ALTER TABLE invites ADD COLUMN for_whom TEXT;
