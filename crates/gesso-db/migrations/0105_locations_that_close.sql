-- What belongs to a location keeps saying so when the location is gone. It had
-- no row any more then, which means that it is for all of them. Who works on
-- what is read from this table, so the view goes and comes back as it was.
DROP VIEW person_rights;

CREATE TABLE location_where_new (
    item_id  TEXT PRIMARY KEY REFERENCES items (id) ON DELETE CASCADE,
    -- Id of a location, also of one that is gone.
    owner    TEXT,
    at       TEXT NOT NULL CHECK (json_type(at) = 'object')
) STRICT;
INSERT INTO location_where_new (item_id, owner, at) SELECT item_id, owner, at FROM location_where;
DROP TABLE location_where;
ALTER TABLE location_where_new RENAME TO location_where;
CREATE INDEX location_where_owner_idx ON location_where (owner) WHERE owner IS NOT NULL;

CREATE VIEW person_rights AS
    SELECT s.user_id, s.role, s.design, s.role_id, s.role_name, s.holds,
           CASE WHEN s.places IS NULL
                  OR NOT EXISTS (SELECT 1 FROM location_where WHERE owner IS NOT NULL)
                THEN s.places
                ELSE (SELECT json_group_array(json(p.place)) FROM (
                    SELECT e.value AS place FROM json_each(s.places) e
                    UNION ALL
                    SELECT json_object('kind', 'item', 'collection', i.collection_id, 'id', i.id)
                      FROM json_each(s.places) e
                      JOIN location_where w ON w.owner = json_extract(e.value, '$.id')
                      JOIN items i ON i.id = w.item_id
                     WHERE json_extract(e.value, '$.kind') = 'item') p)
           END AS places
    FROM (SELECT u.id AS user_id, u.role, u.may_design AS design, r.id AS role_id,
                 r.name AS role_name, r.holds,
                 CASE r.reach WHEN 'person' THEN coalesce(u.places, '[]')
                              WHEN 'places' THEN r.places END AS places
          FROM users u LEFT JOIN roles r ON r.id = u.role_id) s;

-- What the location said until from_day. NULL is what the entry says.
ALTER TABLE location_offers ADD COLUMN offered_before INTEGER CHECK (offered_before IN (0, 1));
