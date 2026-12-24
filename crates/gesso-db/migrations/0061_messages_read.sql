-- Messages that somebody has read while an older one is still new. Everything up
-- to messages_seen counts as read, so this holds only what lies above it.
CREATE TABLE messages_read (
    submission_id INTEGER NOT NULL REFERENCES form_submissions(id) ON DELETE CASCADE,
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (submission_id, user_id)
) WITHOUT ROWID;
CREATE INDEX messages_read_user ON messages_read(user_id);
