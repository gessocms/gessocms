-- Ids of the blocks in `patch_json` that the server built from its ready-made
-- sections. Whoever keeps a suggestion needs no permission for their look.
ALTER TABLE changes ADD COLUMN built_json TEXT;
