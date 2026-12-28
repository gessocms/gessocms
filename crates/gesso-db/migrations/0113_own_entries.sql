-- The entry of a content type that stands for an account, such as its own
-- author. New items name it where they ask who wrote them.
CREATE TABLE own_entries (
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    collection_id TEXT NOT NULL REFERENCES collections(id) ON DELETE CASCADE,
    item_id       TEXT NOT NULL REFERENCES items(id) ON DELETE CASCADE,
    PRIMARY KEY (user_id, collection_id)
) WITHOUT ROWID;
CREATE INDEX own_entries_collection ON own_entries (collection_id);
CREATE INDEX own_entries_item ON own_entries (item_id);
