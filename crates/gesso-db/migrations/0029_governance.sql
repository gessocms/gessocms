-- Roles with named permissions, a site-wide approval policy, a readable audit
-- log, and notifications about schedules, mentions and review requests.

-- Contributor and Reviewer join the role list. A CHECK cannot be changed in
-- place, and rebuilding `users` would cascade into every child row, so each
-- column is replaced instead.
ALTER TABLE users ADD COLUMN role_next TEXT NOT NULL DEFAULT 'viewer'
    CHECK (role_next IN ('owner', 'editor', 'contributor', 'reviewer', 'viewer'));
UPDATE users SET role_next = role;
ALTER TABLE users DROP COLUMN role;
ALTER TABLE users RENAME COLUMN role_next TO role;

ALTER TABLE invites ADD COLUMN role_next TEXT NOT NULL DEFAULT 'viewer'
    CHECK (role_next IN ('owner', 'editor', 'contributor', 'reviewer', 'viewer'));
UPDATE invites SET role_next = role;
ALTER TABLE invites DROP COLUMN role;
ALTER TABLE invites RENAME COLUMN role_next TO role;

-- One row per site that changed its policy. No row means the defaults.
CREATE TABLE site_policies (
    site_id TEXT PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
    require_approval INTEGER NOT NULL DEFAULT 0 CHECK (require_approval IN (0, 1)),
    updated_at INTEGER NOT NULL,
    updated_by TEXT REFERENCES users(id) ON DELETE SET NULL
);

-- Everyone who changed a draft since it was last approved or published. They
-- cannot approve it, whoever pressed Submit.
CREATE TABLE page_draft_editors (
    page_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    edited_at INTEGER NOT NULL,
    PRIMARY KEY (page_id, user_id)
) WITHOUT ROWID;

-- `page_approvals` holds only the current state. This keeps each step and note.
CREATE TABLE page_review_history (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    page_id TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    action TEXT NOT NULL
        CHECK (action IN ('submitted', 'approved', 'changes_requested', 'withdrawn')),
    actor_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    note TEXT NOT NULL,
    revision TEXT NOT NULL,
    at INTEGER NOT NULL
);
CREATE INDEX page_review_history_page ON page_review_history(page_id, id DESC);

-- A change that would reach the live site without a draft of its own: a
-- collection item, the site appearance, an unpublish, a trash. It waits here
-- until someone else approves it. `base` is a digest of the live target when
-- the change was proposed, `digest` covers the whole proposal.
CREATE TABLE review_requests (
    id TEXT PRIMARY KEY,
    site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (length(kind) BETWEEN 1 AND 64),
    target_id TEXT NOT NULL,
    title TEXT NOT NULL,
    payload TEXT NOT NULL CHECK (json_valid(payload)),
    base TEXT NOT NULL,
    digest TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending'
        CHECK (status IN ('pending', 'approved', 'declined', 'withdrawn', 'stale')),
    message TEXT NOT NULL DEFAULT '',
    note TEXT NOT NULL DEFAULT '',
    requested_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    requested_at INTEGER NOT NULL,
    reviewed_by TEXT REFERENCES users(id) ON DELETE SET NULL,
    reviewed_at INTEGER
);
CREATE INDEX review_requests_site ON review_requests(site_id, status, requested_at DESC, id DESC);
CREATE INDEX review_requests_target ON review_requests(target_id) WHERE status = 'pending';

-- Set when an owner scheduled past the approval policy. An edit to the draft
-- still makes the schedule stale, so it covers exactly what the owner saw.
ALTER TABLE page_schedules ADD COLUMN bypass INTEGER NOT NULL DEFAULT 0 CHECK (bypass IN (0, 1));
-- Whether the person who scheduled it was told about a stale or failed result.
ALTER TABLE page_schedules ADD COLUMN reported INTEGER NOT NULL DEFAULT 0 CHECK (reported IN (0, 1));
ALTER TABLE page_schedules ADD COLUMN reason TEXT;
UPDATE page_schedules SET reported = 1 WHERE status <> 'pending';
CREATE INDEX page_schedules_unreported ON page_schedules(page_id)
    WHERE status IN ('stale', 'failed') AND reported = 0;

-- The name of the subject when the event happened, so a row about a deleted
-- page still says which page it was.
ALTER TABLE audit_log ADD COLUMN label TEXT;
UPDATE audit_log SET label = COALESCE(
    (SELECT title FROM pages WHERE id = audit_log.subject),
    (SELECT name FROM users WHERE id = audit_log.subject)
) WHERE subject IS NOT NULL;
CREATE INDEX audit_event ON audit_log(event, id DESC);
CREATE INDEX audit_actor ON audit_log(actor, id DESC);

-- Notifications are no longer only about pages. Nothing references this
-- table, so it can be rebuilt.
CREATE TABLE editorial_notifications_next (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(16)))),
    recipient_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    actor_id TEXT REFERENCES users(id) ON DELETE SET NULL,
    kind TEXT NOT NULL CHECK (kind IN ('comment', 'reply', 'mention', 'resolved', 'reopened',
        'review_submitted', 'review_approved', 'changes_requested', 'review_withdrawn',
        'request_submitted', 'request_approved', 'request_declined', 'request_withdrawn',
        'request_stale',
        'schedule_published', 'schedule_cancelled', 'schedule_stale', 'schedule_failed')),
    page_id TEXT REFERENCES pages(id) ON DELETE CASCADE,
    thread_id TEXT REFERENCES page_comment_threads(id) ON DELETE CASCADE,
    review_id TEXT REFERENCES review_requests(id) ON DELETE CASCADE,
    detail TEXT NOT NULL DEFAULT '',
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%fZ', 'now')),
    read_at TEXT,
    CHECK (page_id IS NOT NULL OR review_id IS NOT NULL)
);
INSERT INTO editorial_notifications_next
    (id, recipient_id, actor_id, kind, page_id, thread_id, created_at, read_at)
    SELECT id, recipient_id, actor_id, kind, page_id, thread_id, created_at, read_at
    FROM editorial_notifications;
DROP TABLE editorial_notifications;
ALTER TABLE editorial_notifications_next RENAME TO editorial_notifications;
CREATE INDEX editorial_notifications_recipient
    ON editorial_notifications (recipient_id, created_at DESC, id DESC);
CREATE INDEX editorial_notifications_unread
    ON editorial_notifications (recipient_id) WHERE read_at IS NULL;
CREATE INDEX editorial_notifications_page ON editorial_notifications (page_id);
CREATE INDEX editorial_notifications_thread ON editorial_notifications (thread_id);
CREATE INDEX editorial_notifications_review ON editorial_notifications (review_id);
