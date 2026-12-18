-- Per-site first-party extension install state and config.
CREATE TABLE IF NOT EXISTS site_extensions (
    site_id      TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    extension_id TEXT NOT NULL,
    enabled      INTEGER NOT NULL DEFAULT 1 CHECK (enabled IN (0, 1)),
    config_json  TEXT NOT NULL DEFAULT '{}'
                 CHECK (json_valid(config_json) AND json_type(config_json) = 'object'),
    updated_at   INTEGER NOT NULL,
    PRIMARY KEY (site_id, extension_id)
);

CREATE INDEX IF NOT EXISTS site_extensions_site_idx ON site_extensions (site_id);
