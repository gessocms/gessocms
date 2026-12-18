-- Page trash and 301 redirects when a published slug changes.

ALTER TABLE pages ADD COLUMN deleted_at INTEGER
    CHECK (deleted_at IS NULL OR deleted_at > 0);

CREATE INDEX IF NOT EXISTS pages_site_deleted_idx
    ON pages (site_id, deleted_at);

CREATE TABLE IF NOT EXISTS page_redirects (
    id         TEXT PRIMARY KEY,
    site_id    TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    from_slug  TEXT NOT NULL,
    to_slug    TEXT NOT NULL,
    page_id    TEXT NOT NULL REFERENCES pages(id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    UNIQUE (site_id, from_slug)
);

CREATE INDEX IF NOT EXISTS page_redirects_page_idx
    ON page_redirects (page_id);
