-- Initial schema. Small on purpose; each feature adds its own migration.
CREATE TABLE IF NOT EXISTS meta (
    key   TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

INSERT OR IGNORE INTO meta (key, value) VALUES ('created_by', 'gesso 0.0.1');
