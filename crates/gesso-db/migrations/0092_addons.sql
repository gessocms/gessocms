-- Add-ons that a person brought to a site: the whole file of each, as it came,
-- so that it can be given out again and compared with its SHA-256. The versions
-- before the one in use are kept for a way back.
CREATE TABLE addons (
    site_id      TEXT NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    addon_id     TEXT NOT NULL,             -- corner-shop
    sha256       TEXT NOT NULL,             -- of file, in hex
    version      TEXT NOT NULL,             -- 1.0.0
    file         BLOB NOT NULL,
    source       TEXT,                      -- the address it came from, NULL for a file
    installed_at INTEGER NOT NULL,
    installed_by TEXT REFERENCES users (id) ON DELETE SET NULL,
    in_use       INTEGER NOT NULL DEFAULT 0 CHECK (in_use IN (0, 1)),
    PRIMARY KEY (site_id, addon_id, sha256)
) STRICT;
CREATE UNIQUE INDEX addons_in_use ON addons (site_id, addon_id) WHERE in_use = 1;
