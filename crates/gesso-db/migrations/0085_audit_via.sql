-- The name of the key or app that did it for the person. NULL for the person.
ALTER TABLE audit_log ADD COLUMN via TEXT;
