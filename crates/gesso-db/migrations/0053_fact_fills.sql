-- One's own details put in place of the made-up ones of a starter, in every
-- place at once, so that it can be taken back as one change.
CREATE TABLE fact_fills (
    id          TEXT PRIMARY KEY,
    site_id     TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    user_id     TEXT REFERENCES users(id) ON DELETE SET NULL,
    at          INTEGER NOT NULL,
    places_json TEXT NOT NULL CHECK (json_valid(places_json)),
    undone_at   INTEGER
);
CREATE INDEX fact_fills_site ON fact_fills (site_id, at);
