-- Roles of the site's own: a name, what it may do, and where.
CREATE TABLE roles (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL COLLATE NOCASE UNIQUE,
    -- JSON list of permissions, see gesso_core::roles.
    holds       TEXT NOT NULL CHECK (json_type(holds) = 'array'),
    -- Everywhere, in the places of the role, or in places that each person has
    -- for themselves.
    reach       TEXT NOT NULL CHECK (reach IN ('everywhere', 'places', 'person')),
    -- JSON list, see gesso_core::reach.
    places      TEXT NOT NULL DEFAULT '[]' CHECK (json_type(places) = 'array'),
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL
);

-- 'custom' joins the role list. A CHECK cannot be changed in place, so a new
-- column takes over the name, as in 0029.
ALTER TABLE users ADD COLUMN role_next TEXT NOT NULL DEFAULT 'viewer'
    CHECK (role_next IN ('owner', 'editor', 'contributor', 'reviewer', 'viewer', 'custom'));
UPDATE users SET role_next = role;
ALTER TABLE users DROP COLUMN role;
ALTER TABLE users RENAME COLUMN role_next TO role;
ALTER TABLE users ADD COLUMN role_id TEXT REFERENCES roles (id)
    CHECK ((role_id IS NOT NULL) = (role = 'custom'));
-- Where this person works, for a role that leaves it to the person.
ALTER TABLE users ADD COLUMN places TEXT CHECK (places IS NULL OR json_type(places) = 'array');
CREATE INDEX users_role_id_idx ON users (role_id) WHERE role_id IS NOT NULL;

ALTER TABLE invites ADD COLUMN role_next TEXT NOT NULL DEFAULT 'viewer'
    CHECK (role_next IN ('owner', 'editor', 'contributor', 'reviewer', 'viewer', 'custom'));
UPDATE invites SET role_next = role;
ALTER TABLE invites DROP COLUMN role;
ALTER TABLE invites RENAME COLUMN role_next TO role;
ALTER TABLE invites ADD COLUMN role_id TEXT REFERENCES roles (id) ON DELETE CASCADE
    CHECK ((role_id IS NOT NULL) = (role = 'custom'));
ALTER TABLE invites ADD COLUMN places TEXT CHECK (places IS NULL OR json_type(places) = 'array');

-- What everybody may do and where, in one place for all who ask. The five
-- roles that every site has hold what gesso_core::roles says.
CREATE VIEW person_rights AS
    SELECT u.id AS user_id, u.role, u.may_design AS design, r.id AS role_id, r.name AS role_name,
           r.holds,
           CASE r.reach WHEN 'person' THEN coalesce(u.places, '[]')
                        WHEN 'places' THEN r.places END AS places
    FROM users u LEFT JOIN roles r ON r.id = u.role_id;
