-- Durable delivery: webhook events and notification mail wait in the database
-- until they are accepted, so a restart or a receiver outage loses nothing.

-- More event types than the original limit of four.
ALTER TABLE webhooks ADD COLUMN events_next TEXT NOT NULL DEFAULT '["page.published"]'
    CHECK (json_valid(events_next) AND json_type(events_next) = 'array'
           AND json_array_length(events_next) BETWEEN 1 AND 64);
UPDATE webhooks SET events_next = events;
ALTER TABLE webhooks DROP COLUMN events;
ALTER TABLE webhooks RENAME COLUMN events_next TO events;

-- Each row is now a queued delivery as well as its log entry. `payload` is the
-- exact body to send. Rows from before this migration have none.
CREATE TABLE webhook_deliveries_next (
    id              TEXT PRIMARY KEY,
    webhook_id      TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
    event           TEXT NOT NULL CHECK (length(event) BETWEEN 1 AND 64),
    payload         TEXT CHECK (payload IS NULL OR json_valid(payload)),
    status          TEXT NOT NULL CHECK (status IN ('pending', 'success', 'failed')),
    response_code   INTEGER,
    error           TEXT CHECK (error IS NULL OR length(error) <= 200),
    attempts        INTEGER NOT NULL CHECK (attempts >= 0),
    created_at      INTEGER NOT NULL,
    completed_at    INTEGER,
    next_attempt_at INTEGER,
    redelivery_of   TEXT,
    CHECK (status <> 'pending' OR (payload IS NOT NULL AND next_attempt_at IS NOT NULL))
);
INSERT INTO webhook_deliveries_next
    (id, webhook_id, event, status, response_code, error, attempts, created_at, completed_at)
    SELECT id, webhook_id, event,
           CASE status WHEN 'pending' THEN 'failed' ELSE status END,
           response_code,
           CASE status WHEN 'pending' THEN 'lost when the server stopped' ELSE error END,
           attempts, created_at, COALESCE(completed_at, created_at)
    FROM webhook_deliveries;
DROP TABLE webhook_deliveries;
ALTER TABLE webhook_deliveries_next RENAME TO webhook_deliveries;
CREATE INDEX webhook_deliveries_webhook_created_idx
    ON webhook_deliveries (webhook_id, created_at DESC, id DESC);
CREATE INDEX webhook_deliveries_due
    ON webhook_deliveries (next_attempt_at, id) WHERE status = 'pending';

-- Retention deletes by age.
CREATE INDEX form_submissions_age ON form_submissions(form_id, created_at);

-- Optional mail server for editorial notifications. Secrets inside `settings`
-- are sealed, as they are for forms.
CREATE TABLE site_mail (
    site_id TEXT PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
    enabled INTEGER NOT NULL DEFAULT 0 CHECK (enabled IN (0, 1)),
    settings TEXT NOT NULL CHECK (json_valid(settings) AND json_type(settings) = 'object'),
    updated_at INTEGER NOT NULL
);

-- Which notifications a person wants by mail. No row means the defaults.
CREATE TABLE notification_preferences (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    mentions INTEGER NOT NULL DEFAULT 1 CHECK (mentions IN (0, 1)),
    comments INTEGER NOT NULL DEFAULT 1 CHECK (comments IN (0, 1)),
    reviews INTEGER NOT NULL DEFAULT 1 CHECK (reviews IN (0, 1)),
    schedules INTEGER NOT NULL DEFAULT 1 CHECK (schedules IN (0, 1)),
    forms INTEGER NOT NULL DEFAULT 0 CHECK (forms IN (0, 1))
);

CREATE TABLE mail_outbox (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    site_id TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    recipient TEXT NOT NULL,
    subject TEXT NOT NULL,
    body TEXT NOT NULL,
    status TEXT NOT NULL DEFAULT 'pending' CHECK (status IN ('pending', 'failed')),
    attempts INTEGER NOT NULL DEFAULT 0,
    next_attempt_at INTEGER NOT NULL,
    error TEXT,
    created_at INTEGER NOT NULL
);
CREATE INDEX mail_outbox_due ON mail_outbox(next_attempt_at, id) WHERE status = 'pending';
CREATE INDEX mail_outbox_site ON mail_outbox(site_id, id DESC);
