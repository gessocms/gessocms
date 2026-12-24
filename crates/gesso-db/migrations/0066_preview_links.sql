-- Links that show a draft to people without an account. Only a hash of the
-- secret in the address is stored.
CREATE TABLE preview_links (
    id            TEXT PRIMARY KEY,
    token_hash    BLOB NOT NULL UNIQUE CHECK (length(token_hash) = 32),
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    -- One page or item. Without it the link shows the whole draft site.
    target_kind   TEXT CHECK (target_kind IN ('page', 'item')),
    target_id     TEXT,
    password_hash TEXT,
    comments      INTEGER NOT NULL CHECK (comments IN (0, 1)),
    -- Who it is for, so that the team can tell links apart. Guests never see it.
    note          TEXT CHECK (note IS NULL OR length(note) BETWEEN 1 AND 80),
    -- The link shows no more than this person may share, so it goes with them.
    created_by    TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    created_at    INTEGER NOT NULL,
    expires_at    INTEGER NOT NULL,
    CHECK ((target_id IS NULL) = (target_kind IS NULL))
);
CREATE INDEX preview_links_site ON preview_links (site_id, created_at DESC);
CREATE INDEX preview_links_target ON preview_links (target_id) WHERE target_id IS NOT NULL;
CREATE INDEX preview_links_creator ON preview_links (created_by);

-- A thread that a guest began. Whoever holds the link can read all of it.
ALTER TABLE comment_threads ADD COLUMN link_id TEXT
    REFERENCES preview_links(id) ON DELETE SET NULL;
CREATE INDEX comment_threads_link ON comment_threads (link_id) WHERE link_id IS NOT NULL;

-- Rebuilt so that a number is never given twice: `guest_news` and
-- `mail_outbox` remember how far somebody is by the number of a message.
CREATE TABLE comment_messages_next (
    sequence   INTEGER PRIMARY KEY AUTOINCREMENT,
    id         TEXT NOT NULL UNIQUE,
    thread_id  TEXT NOT NULL REFERENCES comment_threads(id) ON DELETE CASCADE,
    author_id  TEXT REFERENCES users(id) ON DELETE SET NULL,
    -- What a guest called themselves. Nobody has checked it.
    guest_name TEXT CHECK (guest_name IS NULL OR length(guest_name) BETWEEN 1 AND 60),
    body       TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO comment_messages_next (sequence, id, thread_id, author_id, body, created_at)
    SELECT sequence, id, thread_id, author_id, body, created_at FROM comment_messages;
DROP TABLE comment_messages;
ALTER TABLE comment_messages_next RENAME TO comment_messages;
CREATE INDEX comment_messages_thread ON comment_messages (thread_id, sequence);

-- How far each member has read what guests wrote about a draft. What is new is
-- counted from the messages, so nothing here has to follow when one is deleted.
CREATE TABLE guest_news (
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    target_id TEXT NOT NULL,
    -- The last message (`comment_messages.sequence`) that is not new any more.
    seen      INTEGER NOT NULL,
    read_at   TEXT,
    PRIMARY KEY (user_id, target_id)
) WITHOUT ROWID;
CREATE INDEX guest_news_target ON guest_news (target_id);

-- A mail about guests is written when it goes out, for this member and with
-- what came after this message. Until then it waits without any text.
ALTER TABLE mail_outbox ADD COLUMN member_id TEXT REFERENCES users(id) ON DELETE CASCADE;
ALTER TABLE mail_outbox ADD COLUMN after_message INTEGER;
CREATE UNIQUE INDEX mail_outbox_member ON mail_outbox (site_id, member_id)
    WHERE member_id IS NOT NULL AND status = 'pending';

-- Schedules that a restore ended before the schema could say why. Those who made
-- them have not heard of it.
CREATE TABLE IF NOT EXISTS restored_schedules (page_id TEXT);
UPDATE schedules SET reason = 'a backup was restored after that time', reported = 0
    WHERE target_id IN (SELECT page_id FROM restored_schedules);
DROP TABLE restored_schedules;

CREATE TRIGGER pages_deleted_links AFTER DELETE ON pages
BEGIN
    DELETE FROM preview_links WHERE target_id = OLD.id;
    DELETE FROM guest_news WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_links AFTER DELETE ON items
BEGIN
    DELETE FROM preview_links WHERE target_id = OLD.id;
    DELETE FROM guest_news WHERE target_id = OLD.id;
END;
