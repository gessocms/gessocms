-- The day a page or an item goes offline by itself. What becomes of it is told
-- to the person who chose the day in the same step, so nothing waits here for a
-- report.
CREATE TABLE end_dates (
    target_kind TEXT NOT NULL CHECK (target_kind IN ('page', 'item')),
    target_id   TEXT PRIMARY KEY,
    actor       TEXT REFERENCES users(id) ON DELETE SET NULL,
    end_at      TEXT NOT NULL,
    due_at      INTEGER NOT NULL,
    -- An owner chose it past the approval that the site asks for.
    bypass      INTEGER NOT NULL DEFAULT 0 CHECK (bypass IN (0, 1)),
    status      TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'done', 'failed')),
    reason      TEXT
);
CREATE INDEX end_dates_due ON end_dates (due_at) WHERE status = 'pending';
CREATE INDEX end_dates_at ON end_dates (due_at, target_id);
-- Whoever takes it off the site, or puts it into the trash, has done it already.
CREATE TRIGGER pages_ended AFTER UPDATE OF published_at, deleted_at ON pages
WHEN (OLD.published_at IS NOT NULL AND NEW.published_at IS NULL)
  OR (OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL)
BEGIN
    DELETE FROM end_dates WHERE target_id = NEW.id AND status = 'pending';
END;
CREATE TRIGGER items_ended AFTER UPDATE OF published_at, deleted_at ON items
WHEN (OLD.published_at IS NOT NULL AND NEW.published_at IS NULL)
  OR (OLD.deleted_at IS NULL AND NEW.deleted_at IS NOT NULL)
BEGIN
    DELETE FROM end_dates WHERE target_id = NEW.id AND status = 'pending';
END;
CREATE TRIGGER pages_deleted_end AFTER DELETE ON pages
BEGIN
    DELETE FROM end_dates WHERE target_id = OLD.id;
    DELETE FROM release_entries WHERE target_id = OLD.id
        AND release_id IN (SELECT id FROM releases WHERE state <> 'published');
END;
CREATE TRIGGER items_deleted_end AFTER DELETE ON items
BEGIN
    DELETE FROM end_dates WHERE target_id = OLD.id;
    DELETE FROM release_entries WHERE target_id = OLD.id
        AND release_id IN (SELECT id FROM releases WHERE state <> 'published');
END;

-- Several drafts and changes under one name that are reviewed, planned,
-- published and taken back in one step.
CREATE TABLE releases (
    id           TEXT PRIMARY KEY,
    site_id      TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    name         TEXT NOT NULL,
    note         TEXT NOT NULL DEFAULT '',
    state        TEXT NOT NULL DEFAULT 'open'
                 CHECK (state IN ('open', 'planned', 'published', 'put_back')),
    review       TEXT NOT NULL DEFAULT 'none'
                 CHECK (review IN ('none', 'in_review', 'changes_requested', 'approved')),
    submitted_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    reviewed_by  TEXT REFERENCES users(id) ON DELETE SET NULL,
    review_note  TEXT NOT NULL DEFAULT '',
    reviewed_at  INTEGER,
    -- Who planned it, and for when. A plan that did not work leaves its reason.
    actor        TEXT REFERENCES users(id) ON DELETE SET NULL,
    publish_at   TEXT,
    due_at       INTEGER,
    bypass       INTEGER NOT NULL DEFAULT 0 CHECK (bypass IN (0, 1)),
    reason       TEXT,
    created_by   TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at   INTEGER NOT NULL,
    updated_at   INTEGER NOT NULL,
    published_at INTEGER,
    published_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    CHECK (state <> 'planned' OR due_at IS NOT NULL)
);
CREATE INDEX releases_site ON releases (site_id, updated_at DESC);
CREATE INDEX releases_due ON releases (due_at) WHERE state = 'planned';

CREATE TABLE release_entries (
    id          TEXT PRIMARY KEY,
    release_id  TEXT NOT NULL REFERENCES releases(id) ON DELETE CASCADE,
    -- 'page' and 'item' stand for a draft. Everything else has no draft of its
    -- own and names a change as a request for approval does, such as
    -- 'appearance.update'. That one holds what it changes.
    kind        TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 64),
    target_id   TEXT NOT NULL,
    title       TEXT NOT NULL DEFAULT '',
    payload     TEXT CHECK (payload IS NULL OR json_valid(payload)),
    base        TEXT,
    added_by    TEXT REFERENCES users(id) ON DELETE SET NULL,
    added_at    INTEGER NOT NULL,
    -- What the way back needs: the version that went online, whether visitors
    -- saw an older one, and what a change without a draft replaced.
    version     TEXT,
    was_public  INTEGER NOT NULL DEFAULT 0 CHECK (was_public IN (0, 1)),
    undo        TEXT CHECK (undo IS NULL OR json_valid(undo)),
    UNIQUE (release_id, kind, target_id)
);
CREATE INDEX release_entries_target ON release_entries (target_id);

-- A draft that waits for its release has a plan like any other. The release
-- publishes all of them, or none.
ALTER TABLE schedules ADD COLUMN release_id TEXT REFERENCES releases(id) ON DELETE SET NULL;
CREATE INDEX schedules_release ON schedules (release_id) WHERE release_id IS NOT NULL;

-- More kinds of news, and news about a release. A CHECK cannot be changed in
-- place, and `mail_outbox` points here, so what it says is put aside meanwhile.
CREATE TABLE notifications_aside AS SELECT * FROM editorial_notifications;
CREATE TABLE mail_aside AS SELECT id, notice_id FROM mail_outbox WHERE notice_id IS NOT NULL;
UPDATE mail_outbox SET notice_id = NULL WHERE notice_id IS NOT NULL;
DROP TABLE editorial_notifications;
CREATE TABLE editorial_notifications (
    id           TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    recipient_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    actor_id     TEXT REFERENCES users(id) ON DELETE SET NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('comment', 'reply', 'mention', 'resolved', 'reopened',
        'review_submitted', 'review_approved', 'changes_requested', 'review_withdrawn',
        'request_submitted', 'request_approved', 'request_declined', 'request_stale',
        'schedule_published', 'schedule_cancelled', 'schedule_stale', 'schedule_failed',
        'end_done', 'end_failed', 'end_cancelled',
        'release_submitted', 'release_approved', 'release_changes_requested',
        'release_published', 'release_failed', 'release_cancelled', 'suggested')),
    target_kind  TEXT CHECK (target_kind IN ('page', 'item')),
    target_id    TEXT,
    thread_id    TEXT REFERENCES comment_threads(id) ON DELETE CASCADE,
    review_id    TEXT REFERENCES review_requests(id) ON DELETE CASCADE,
    detail       TEXT NOT NULL DEFAULT '',
    created_at   TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    read_at      TEXT,
    release_id   TEXT REFERENCES releases(id) ON DELETE CASCADE,
    CHECK ((target_id IS NULL) = (target_kind IS NULL)),
    CHECK (target_id IS NOT NULL OR review_id IS NOT NULL OR release_id IS NOT NULL)
);
INSERT INTO editorial_notifications (id, recipient_id, actor_id, kind, target_kind, target_id,
        thread_id, review_id, detail, created_at, read_at)
    SELECT id, recipient_id, actor_id, kind, target_kind, target_id, thread_id, review_id, detail,
        created_at, read_at FROM notifications_aside ORDER BY rowid;
UPDATE mail_outbox SET notice_id = (SELECT notice_id FROM mail_aside a WHERE a.id = mail_outbox.id)
    WHERE id IN (SELECT id FROM mail_aside);
DROP TABLE mail_aside;
DROP TABLE notifications_aside;
CREATE INDEX editorial_notifications_recipient
    ON editorial_notifications (recipient_id, created_at DESC, id DESC);
CREATE INDEX editorial_notifications_unread
    ON editorial_notifications (recipient_id, created_at DESC) WHERE read_at IS NULL;
CREATE INDEX editorial_notifications_target ON editorial_notifications (target_id);
CREATE INDEX editorial_notifications_thread ON editorial_notifications (thread_id);
CREATE INDEX editorial_notifications_review ON editorial_notifications (review_id);
CREATE INDEX editorial_notifications_release ON editorial_notifications (release_id)
    WHERE release_id IS NOT NULL;
