-- The next delivery of each webhook, without a look at all that wait. A webhook
-- sends one at a time, and one that is busy or paused can have thousands.
CREATE INDEX webhook_deliveries_next
    ON webhook_deliveries (webhook_id, next_attempt_at, created_at) WHERE status = 'pending';
DROP INDEX webhook_deliveries_due;
