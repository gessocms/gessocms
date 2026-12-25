-- Keys for the API are connections too: they end where the others end, and
-- count towards the same limit. These columns are only filled for them.
--
-- What the key may do, as names with a space between them. A key with scopes
-- does not open /mcp.
ALTER TABLE ai_connections ADD COLUMN scopes TEXT;
-- The ids of the only collections it may touch, as JSON. NULL is all of them.
ALTER TABLE ai_connections ADD COLUMN collections_json TEXT;
