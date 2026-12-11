-- Media library (issue #6). `id` is the SHA-256 (lowercase hex) of the bytes
-- the user uploaded, so a repeated upload maps to the same row. Files live on
-- disk under <data dir>/media/<id[0..2]>/; this table only describes them.

CREATE TABLE IF NOT EXISTS media (
    id            TEXT PRIMARY KEY CHECK (length(id) = 64),
    mime          TEXT NOT NULL
                  CHECK (mime IN ('image/jpeg', 'image/png', 'image/webp', 'image/gif', 'image/svg+xml')),
    ext           TEXT NOT NULL CHECK (ext IN ('jpg', 'png', 'webp', 'gif', 'svg')),
    bytes         INTEGER NOT NULL CHECK (bytes >= 0),  -- size of the stored (sanitized) original
    width         INTEGER NOT NULL CHECK (width >= 0),  -- 0 = unknown (SVG without a size)
    height        INTEGER NOT NULL CHECK (height >= 0),
    original_name TEXT NOT NULL,                        -- display only, never used as a path
    alt           TEXT NOT NULL DEFAULT '',
    uploaded_by   TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS media_created ON media(created_at DESC, id DESC);

-- Resized copies (never larger than the original), one row per width.
CREATE TABLE IF NOT EXISTS media_variants (
    media_id TEXT NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    width    INTEGER NOT NULL CHECK (width > 0),
    height   INTEGER NOT NULL CHECK (height > 0),
    bytes    INTEGER NOT NULL CHECK (bytes >= 0),
    PRIMARY KEY (media_id, width)
);
