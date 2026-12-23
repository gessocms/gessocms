-- The library takes documents, audio and video besides images. The checks on
-- `mime` and `ext` cannot be changed in place, so the table is built again.
-- Its children come first: dropping a parent deletes the rows that refer to it.

CREATE TABLE media_new (
    id            TEXT PRIMARY KEY CHECK (length(id) = 64),
    kind          TEXT NOT NULL CHECK (kind IN ('image', 'video', 'audio', 'document')),
    mime          TEXT NOT NULL,
    ext           TEXT NOT NULL,
    bytes         INTEGER NOT NULL CHECK (bytes >= 0),  -- size of the stored original
    width         INTEGER NOT NULL CHECK (width >= 0),  -- 0 = unknown, or nothing to see
    height        INTEGER NOT NULL CHECK (height >= 0),
    duration_ms   INTEGER CHECK (duration_ms >= 0),     -- audio and video, when the file says
    original_name TEXT NOT NULL,                        -- display only, never used as a path
    alt           TEXT NOT NULL DEFAULT '',
    uploaded_by   TEXT REFERENCES users(id) ON DELETE SET NULL,
    created_at    INTEGER NOT NULL
);
INSERT INTO media_new (id, kind, mime, ext, bytes, width, height, original_name, alt, uploaded_by, created_at)
    SELECT id, 'image', mime, ext, bytes, width, height, original_name, alt, uploaded_by, created_at FROM media;

CREATE TABLE media_variants_new (
    media_id TEXT NOT NULL REFERENCES media_new(id) ON DELETE CASCADE,
    width    INTEGER NOT NULL CHECK (width > 0),
    height   INTEGER NOT NULL CHECK (height > 0),
    bytes    INTEGER NOT NULL CHECK (bytes >= 0),
    PRIMARY KEY (media_id, width)
);
INSERT INTO media_variants_new SELECT media_id, width, height, bytes FROM media_variants;

CREATE TABLE media_without_webp_new (
    media_id TEXT PRIMARY KEY REFERENCES media_new(id) ON DELETE CASCADE
) WITHOUT ROWID;
INSERT INTO media_without_webp_new SELECT media_id FROM media_without_webp;

DROP TABLE media_variants;
DROP TABLE media_without_webp;
DROP TABLE media;
ALTER TABLE media_new RENAME TO media;
ALTER TABLE media_variants_new RENAME TO media_variants;
ALTER TABLE media_without_webp_new RENAME TO media_without_webp;
CREATE INDEX media_created ON media(created_at DESC, id DESC);
CREATE INDEX media_by_kind ON media(kind, created_at DESC, id DESC);

-- Captions of a video. The text is a WebVTT file of the library.
CREATE TABLE media_captions (
    video_id   TEXT NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    media_id   TEXT NOT NULL REFERENCES media(id) ON DELETE CASCADE,
    language   TEXT NOT NULL,                           -- such as en or pt-BR
    label      TEXT NOT NULL,                           -- as the player's menu shows it
    is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1)),
    position   INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (video_id, language)
) WITHOUT ROWID;
CREATE INDEX media_captions_file ON media_captions(media_id);
