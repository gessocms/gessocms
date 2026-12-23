-- Views of a collection's items that people come back to: a search, filters,
-- a sort and the columns, under a name. A view belongs to who made it. A
-- shared one is there for everybody and stays when that account goes.
CREATE TABLE saved_views (
    id            TEXT PRIMARY KEY,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    owner         TEXT REFERENCES users(id) ON DELETE SET NULL,
    shared        INTEGER NOT NULL DEFAULT 0 CHECK (shared IN (0, 1)),
    name          TEXT NOT NULL,
    query_json    TEXT NOT NULL,
    created_at    INTEGER NOT NULL
);
CREATE INDEX saved_views_collection ON saved_views (collection_id, created_at);

CREATE TRIGGER users_deleted_views BEFORE DELETE ON users
BEGIN
    DELETE FROM saved_views WHERE owner = OLD.id AND shared = 0;
END;

-- Counts and lists of a collection ask for this of every item.
CREATE INDEX items_state_idx ON items (collection_id, deleted_at, published_at);
