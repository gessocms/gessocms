-- What a person suggests in a comment waits in the same review as what an app
-- suggests. `app` is then what that person was called.
ALTER TABLE change_sets ADD COLUMN by_person INTEGER NOT NULL DEFAULT 0
    CHECK (by_person IN (0, 1));
CREATE INDEX change_sets_person_idx ON change_sets (user_id) WHERE by_person = 1 AND state = 'open';

-- The conversation in which it was suggested.
ALTER TABLE comment_threads ADD COLUMN change_id TEXT REFERENCES change_sets (id) ON DELETE SET NULL;
CREATE INDEX comment_threads_change_idx ON comment_threads (change_id) WHERE change_id IS NOT NULL;
