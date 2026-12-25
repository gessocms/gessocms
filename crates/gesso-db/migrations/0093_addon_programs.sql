-- The programs of add-ons. A row stands here once an owner has decided about
-- one; without a row, or with is_on = 0, nothing of it ever runs.
CREATE TABLE addon_programs (
    site_id    TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    addon_id   TEXT NOT NULL,
    is_on      INTEGER NOT NULL DEFAULT 0,
    -- What it may do, as a JSON list of names. It gets nothing else.
    allowed    TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(allowed)),
    settings   TEXT NOT NULL DEFAULT '{}' CHECK (json_valid(settings)),
    -- Who decided. What it suggests by itself is suggested for them.
    decided_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    -- Milliseconds since 1970. Only one that runs by itself has a next time.
    next_run   INTEGER,
    last_run   INTEGER,
    -- What went wrong the last time, until it works again.
    problem    TEXT,
    problem_at INTEGER,
    PRIMARY KEY (site_id, addon_id)
) STRICT;

CREATE INDEX addon_programs_due ON addon_programs (next_run) WHERE next_run IS NOT NULL;
