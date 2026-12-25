-- The words a guest pointed at. The block they stand in is found when the
-- comment is written, and these stay when it is gone.
ALTER TABLE comment_threads ADD COLUMN quote TEXT NOT NULL DEFAULT '';
