-- Outbound webhooks: signed HTTP callbacks for publish, unpublish,
-- form submit, and content update. The signing secret is stored only as
-- an AEAD ciphertext. Delivery rows are a recent-status log, not a queue.

CREATE TABLE webhooks (
    id          TEXT PRIMARY KEY,
    url         TEXT NOT NULL CHECK (length(url) BETWEEN 8 AND 2048),
    events      TEXT NOT NULL CHECK (
                    json_valid(events)
                    AND json_type(events) = 'array'
                    AND json_array_length(events) BETWEEN 1 AND 4
                ),
    nonce       BLOB NOT NULL CHECK (length(nonce) = 12),
    ciphertext  BLOB NOT NULL CHECK (length(ciphertext) > 16 AND length(ciphertext) <= 512),
    enabled     INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

CREATE TABLE webhook_deliveries (
    id             TEXT PRIMARY KEY,
    webhook_id     TEXT NOT NULL REFERENCES webhooks(id) ON DELETE CASCADE,
    event          TEXT NOT NULL CHECK (length(event) BETWEEN 1 AND 64),
    status         TEXT NOT NULL CHECK (status IN ('pending', 'success', 'failed')),
    response_code  INTEGER,
    error          TEXT CHECK (error IS NULL OR length(error) <= 200),
    attempts       INTEGER NOT NULL CHECK (attempts >= 0),
    created_at     INTEGER NOT NULL,
    completed_at   INTEGER
);

CREATE INDEX webhook_deliveries_webhook_created_idx
    ON webhook_deliveries (webhook_id, created_at DESC, id DESC);
