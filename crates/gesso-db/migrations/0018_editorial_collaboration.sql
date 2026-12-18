CREATE TABLE page_comment_threads (
    id TEXT PRIMARY KEY,
    page_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    node_id TEXT,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    resolved_at TEXT
);

CREATE INDEX page_comment_threads_page ON page_comment_threads (page_id, created_at, id);

CREATE TABLE page_comment_messages (
    sequence INTEGER PRIMARY KEY,
    id TEXT NOT NULL UNIQUE,
    thread_id TEXT NOT NULL REFERENCES page_comment_threads(id) ON DELETE CASCADE,
    author_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    body TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);

CREATE INDEX page_comment_messages_thread ON page_comment_messages (thread_id, sequence);

CREATE TABLE editorial_notifications (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    recipient_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    actor_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN ('comment', 'reply', 'resolved', 'reopened',
        'review_submitted', 'review_approved', 'changes_requested', 'review_withdrawn')),
    page_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    thread_id TEXT REFERENCES page_comment_threads(id) ON DELETE CASCADE,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    read_at TEXT
);

CREATE INDEX editorial_notifications_recipient
    ON editorial_notifications (recipient_id, created_at DESC, id DESC);
CREATE INDEX editorial_notifications_unread
    ON editorial_notifications (recipient_id) WHERE read_at IS NULL;
CREATE INDEX editorial_notifications_page ON editorial_notifications (page_id);
CREATE INDEX editorial_notifications_thread ON editorial_notifications (thread_id);
