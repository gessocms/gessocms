CREATE TABLE site_appearance (
    site_id TEXT PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
    revision INTEGER NOT NULL,
    document TEXT NOT NULL CHECK(json_valid(document))
);
