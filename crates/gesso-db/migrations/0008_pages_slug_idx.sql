-- Editor page list pages through every site by (slug, id). Without this
-- index each page of results scans and sorts the whole pages table.
CREATE INDEX IF NOT EXISTS pages_slug_id_idx ON pages (slug, id);
