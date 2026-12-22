-- What the last deploys put into a bucket, so the next one sends only files
-- that changed and removes only files that GessoCMS put there.
CREATE TABLE deploy_files (
    target TEXT NOT NULL, -- endpoint, bucket and prefix
    key    TEXT NOT NULL,
    hash   TEXT NOT NULL, -- of what was sent, with its headers
    etag   TEXT NOT NULL, -- the bucket's answer; differs once someone else writes the key
    PRIMARY KEY (target, key)
) WITHOUT ROWID;

-- Photos uploaded before GessoCMS made small WebP versions of them. The server
-- works through this list in the background; new uploads never enter it.
CREATE TABLE media_without_webp (
    media_id TEXT PRIMARY KEY REFERENCES media(id) ON DELETE CASCADE
) WITHOUT ROWID;
INSERT INTO media_without_webp SELECT id FROM media WHERE ext IN ('jpg', 'png');

-- The live site changed since this host last got a copy.
ALTER TABLE deploy_targets ADD COLUMN outdated INTEGER NOT NULL DEFAULT 0 CHECK (outdated IN (0, 1));
