-- The calendar shows what went online on a day, so it asks for a stretch of
-- time and not for every page.
CREATE INDEX pages_online_idx ON pages (published_at, id) WHERE published_at IS NOT NULL;

-- An owner can let an editor read what visitors sent. Nobody may do more than
-- before: it is off for everybody. The view goes and comes back with it.
ALTER TABLE users ADD COLUMN may_read_messages INTEGER NOT NULL DEFAULT 0
    CHECK (may_read_messages IN (0, 1));
ALTER TABLE invites ADD COLUMN may_read_messages INTEGER NOT NULL DEFAULT 0
    CHECK (may_read_messages IN (0, 1));
DROP VIEW person_rights;
CREATE VIEW person_rights AS
    SELECT s.user_id, s.role, s.design, s.messages, s.role_id, s.role_name, s.holds,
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
    FROM (SELECT u.id AS user_id, u.role, u.may_design AS design,
                 u.may_read_messages AS messages, r.id AS role_id,
                 r.name AS role_name, r.holds,
                 CASE r.reach WHEN 'person' THEN coalesce(u.places, '[]')
                              WHEN 'places' THEN r.places END AS places
          FROM users u LEFT JOIN roles r ON r.id = u.role_id) s;
