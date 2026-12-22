-- History, reviews, schedules, comments and notifications were about pages
-- only. Each now names its target: a page or a collection item. A column that
-- can point at two tables has no foreign key, so triggers clean up instead.

DROP TRIGGER pages_revision;
DROP TRIGGER page_schedules_stale;
DROP TRIGGER page_approvals_invalidate;
DROP TRIGGER page_approvals_submitter_removed;
DROP TRIGGER pages_delete_versions;

CREATE TABLE edits (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id   TEXT NOT NULL,
    revision    INTEGER NOT NULL,         -- the draft revision this write produced
    at          INTEGER NOT NULL,
    actor       TEXT,                     -- user id, like audit_log.actor
    client      TEXT,                     -- editor tab that made the write
    batch       TEXT,                     -- client-chosen id; a resend is recognised by it
    change_id   TEXT,                     -- row in `changes`, when there is one
    touched     TEXT,                     -- gesso_core::merge::Touched; NULL = unknown
    PRIMARY KEY (target_id, revision)
) WITHOUT ROWID;
INSERT INTO edits SELECT 'page', page_id, revision, at, actor, client, batch, change_id, touched
    FROM page_edits;
DROP TABLE page_edits;
CREATE UNIQUE INDEX edits_batch ON edits (target_id, batch) WHERE batch IS NOT NULL;

CREATE TABLE changes_next (
    id            TEXT PRIMARY KEY,
    target_kind   TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id     TEXT NOT NULL,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    source        TEXT NOT NULL CHECK (source IN ('user', 'ai')),
    status        TEXT NOT NULL CHECK (status IN ('proposed', 'kept', 'undone')),
    patch_json    TEXT NOT NULL
                  CHECK (json_valid(patch_json) AND json_type(patch_json) = 'array'),
    inverse_json  TEXT NOT NULL
                  CHECK (json_valid(inverse_json) AND json_type(inverse_json) = 'array'),
    created_by    TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL,
    updated_at    INTEGER NOT NULL,
    kept_seq      INTEGER
);
INSERT INTO changes_next SELECT id, 'page', page_id, site_id, source, status, patch_json,
    inverse_json, created_by, created_at, updated_at, kept_seq FROM changes;
DROP TABLE changes;
ALTER TABLE changes_next RENAME TO changes;
CREATE INDEX changes_target_created_idx ON changes (target_id, created_at DESC, id DESC);
CREATE INDEX changes_site_idx ON changes (site_id);
CREATE INDEX changes_target_status_idx ON changes (target_id, status);
CREATE INDEX changes_target_kept_seq_idx ON changes (target_id, kept_seq);

CREATE TABLE schedules (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id  TEXT PRIMARY KEY,
    actor      TEXT REFERENCES users(id) ON DELETE SET NULL,
    publish_at TEXT NOT NULL,
    due_at     INTEGER NOT NULL,
    status     TEXT NOT NULL DEFAULT 'pending'
               CHECK (status IN ('pending', 'published', 'stale', 'failed')),
    -- Set when an owner scheduled past the approval policy. An edit to the draft
    -- still makes the schedule stale, so it covers exactly what the owner saw.
    bypass     INTEGER NOT NULL DEFAULT 0 CHECK (bypass IN (0, 1)),
    -- Whether the outcome was passed on to the person who scheduled it.
    reported   INTEGER NOT NULL DEFAULT 0 CHECK (reported IN (0, 1)),
    reason     TEXT
);
INSERT INTO schedules SELECT 'page', page_id, actor, publish_at, due_at, status, bypass, reported,
    reason FROM page_schedules;
DROP TABLE page_schedules;
CREATE INDEX schedules_due ON schedules (due_at, target_id) WHERE status = 'pending';
CREATE INDEX schedules_unreported ON schedules (target_id) WHERE status <> 'pending' AND reported = 0;

CREATE TABLE approvals (
    target_kind  TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id    TEXT PRIMARY KEY,
    status       TEXT NOT NULL CHECK (status IN ('draft', 'in_review', 'changes_requested', 'approved')),
    revision     TEXT NOT NULL,           -- digest of the draft that was submitted or approved
    submitted_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    reviewed_by  TEXT REFERENCES users(id) ON DELETE SET NULL,
    note         TEXT NOT NULL
);
INSERT INTO approvals SELECT 'page', page_id, status, revision, submitted_by, reviewed_by, note
    FROM page_approvals;
DROP TABLE page_approvals;

-- Everyone who changed a draft since it was last approved or published. They
-- cannot approve it, whoever pressed Submit.
CREATE TABLE draft_editors (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id TEXT NOT NULL,
    user_id   TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    edited_at INTEGER NOT NULL,
    PRIMARY KEY (target_id, user_id)
) WITHOUT ROWID;
INSERT INTO draft_editors SELECT 'page', page_id, user_id, edited_at FROM page_draft_editors;
DROP TABLE page_draft_editors;

-- `approvals` holds only the current state. This keeps each step and note.
CREATE TABLE review_history (
    id        INTEGER PRIMARY KEY AUTOINCREMENT,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id TEXT NOT NULL,
    action    TEXT NOT NULL
              CHECK (action IN ('submitted', 'approved', 'changes_requested', 'withdrawn')),
    actor_id  TEXT REFERENCES users(id) ON DELETE SET NULL,
    note      TEXT NOT NULL,
    revision  TEXT NOT NULL,
    at        INTEGER NOT NULL
);
INSERT INTO review_history SELECT id, 'page', page_id, action, actor_id, note, revision, at
    FROM page_review_history;
DROP TABLE page_review_history;
CREATE INDEX review_history_target ON review_history (target_id, id DESC);

CREATE TABLE comment_threads (
    id          TEXT PRIMARY KEY,
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id   TEXT NOT NULL,
    node_id     TEXT,                     -- a block of a page, or a field key of an item
    created_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    resolved_at TEXT
);
INSERT INTO comment_threads SELECT id, 'page', page_id, node_id, created_at, resolved_at
    FROM page_comment_threads;
CREATE INDEX comment_threads_target ON comment_threads (target_id, created_at, id);

CREATE TABLE comment_messages (
    sequence   INTEGER PRIMARY KEY,
    id         TEXT NOT NULL UNIQUE,
    thread_id  TEXT NOT NULL REFERENCES comment_threads(id) ON DELETE CASCADE,
    author_id  TEXT REFERENCES users(id) ON DELETE SET NULL,
    body       TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 2000),
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now'))
);
INSERT INTO comment_messages SELECT sequence, id, thread_id, author_id, body, created_at
    FROM page_comment_messages;
CREATE INDEX comment_messages_thread ON comment_messages (thread_id, sequence);

CREATE TABLE editorial_notifications_next (
    id           TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    recipient_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    actor_id     TEXT REFERENCES users(id) ON DELETE SET NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('comment', 'reply', 'mention', 'resolved', 'reopened',
        'review_submitted', 'review_approved', 'changes_requested', 'review_withdrawn',
        'request_submitted', 'request_approved', 'request_declined', 'request_stale',
        'schedule_published', 'schedule_cancelled', 'schedule_stale', 'schedule_failed')),
    target_kind  TEXT CHECK (target_kind IN ('page', 'item')),
    target_id    TEXT,
    thread_id    TEXT REFERENCES comment_threads(id) ON DELETE CASCADE,
    review_id    TEXT REFERENCES review_requests(id) ON DELETE CASCADE,
    detail       TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    read_at      TEXT,
    CHECK ((target_id IS NULL) = (target_kind IS NULL)),
    CHECK (target_id IS NOT NULL OR review_id IS NOT NULL)
);
INSERT INTO editorial_notifications_next SELECT id, recipient_id, actor_id, kind,
    iif(page_id IS NULL, NULL, 'page'), page_id, thread_id, review_id, detail, created_at, read_at
    FROM editorial_notifications;
DROP TABLE editorial_notifications;
ALTER TABLE editorial_notifications_next RENAME TO editorial_notifications;
CREATE INDEX editorial_notifications_recipient
    ON editorial_notifications (recipient_id, created_at DESC, id DESC);
CREATE INDEX editorial_notifications_unread
    ON editorial_notifications (recipient_id) WHERE read_at IS NULL;
CREATE INDEX editorial_notifications_target ON editorial_notifications (target_id);
CREATE INDEX editorial_notifications_thread ON editorial_notifications (thread_id);
CREATE INDEX editorial_notifications_review ON editorial_notifications (review_id);
DROP TABLE page_comment_messages;
DROP TABLE page_comment_threads;

-- Counted here, not in code, so no write path can forget it. The writer then
-- fills in who and what; a row left bare counts as "touched everything".
CREATE TRIGGER pages_revision
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE pages SET revision = OLD.revision + 1 WHERE id = NEW.id;
    INSERT INTO edits (target_kind, target_id, revision, at)
    VALUES ('page', NEW.id, OLD.revision + 1, NEW.updated_at);
    DELETE FROM edits WHERE target_id = NEW.id AND revision <= OLD.revision - 499;
    UPDATE schedules SET status = 'stale' WHERE target_id = NEW.id AND status = 'pending';
END;
CREATE TRIGGER items_revision
AFTER UPDATE OF collection_id, slug, data_json, seo_json ON items
WHEN OLD.collection_id IS NOT NEW.collection_id OR OLD.slug IS NOT NEW.slug
     OR OLD.data_json IS NOT NEW.data_json OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE items SET revision = OLD.revision + 1 WHERE id = NEW.id;
    INSERT INTO edits (target_kind, target_id, revision, at)
    VALUES ('item', NEW.id, OLD.revision + 1, NEW.updated_at);
    DELETE FROM edits WHERE target_id = NEW.id AND revision <= OLD.revision - 499;
    UPDATE schedules SET status = 'stale' WHERE target_id = NEW.id AND status = 'pending';
END;

-- Keep an approval tied to the exact draft, including edits made by restore or import.
CREATE TRIGGER pages_unapprove
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json, updated_at ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE approvals SET status = 'draft'
    WHERE target_id = NEW.id AND status IN ('approved', 'in_review');
    UPDATE schedules SET status = 'stale' WHERE target_id = NEW.id AND status = 'pending'
        AND EXISTS (SELECT 1 FROM approvals WHERE target_id = NEW.id);
END;
CREATE TRIGGER items_unapprove
AFTER UPDATE OF collection_id, slug, data_json, seo_json, updated_at ON items
WHEN OLD.collection_id IS NOT NEW.collection_id OR OLD.slug IS NOT NEW.slug
     OR OLD.data_json IS NOT NEW.data_json OR OLD.seo_json IS NOT NEW.seo_json
     OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE approvals SET status = 'draft'
    WHERE target_id = NEW.id AND status IN ('approved', 'in_review');
    UPDATE schedules SET status = 'stale' WHERE target_id = NEW.id AND status = 'pending'
        AND EXISTS (SELECT 1 FROM approvals WHERE target_id = NEW.id);
END;

-- A deleted submitter cannot take part in the review. Keep the target enrolled.
CREATE TRIGGER approvals_submitter_removed
AFTER UPDATE OF submitted_by ON approvals
WHEN OLD.submitted_by IS NOT NULL AND NEW.submitted_by IS NULL AND NEW.status = 'in_review'
BEGIN
    UPDATE approvals SET status = 'draft' WHERE target_id = NEW.target_id;
END;

CREATE TRIGGER pages_deleted AFTER DELETE ON pages
BEGIN
    DELETE FROM versions WHERE target_kind = 'page' AND target_id = OLD.id;
    DELETE FROM edits WHERE target_id = OLD.id;
    DELETE FROM changes WHERE target_id = OLD.id;
    DELETE FROM schedules WHERE target_id = OLD.id;
    DELETE FROM approvals WHERE target_id = OLD.id;
    DELETE FROM draft_editors WHERE target_id = OLD.id;
    DELETE FROM review_history WHERE target_id = OLD.id;
    DELETE FROM editorial_notifications WHERE target_id = OLD.id;
    DELETE FROM comment_threads WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted AFTER DELETE ON items
BEGIN
    DELETE FROM versions WHERE target_kind = 'item' AND target_id = OLD.id;
    DELETE FROM edits WHERE target_id = OLD.id;
    DELETE FROM changes WHERE target_id = OLD.id;
    DELETE FROM schedules WHERE target_id = OLD.id;
    DELETE FROM approvals WHERE target_id = OLD.id;
    DELETE FROM draft_editors WHERE target_id = OLD.id;
    DELETE FROM review_history WHERE target_id = OLD.id;
    DELETE FROM editorial_notifications WHERE target_id = OLD.id;
    DELETE FROM comment_threads WHERE target_id = OLD.id;
END;
