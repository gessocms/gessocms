-- Where a front end of the site's own shows drafts. A link to a draft leads
-- there too, and the content API gives the draft to whoever has the link.
CREATE TABLE front_previews (
    site_id TEXT PRIMARY KEY REFERENCES sites(id) ON DELETE CASCADE,
    address TEXT NOT NULL CHECK (length(address) BETWEEN 1 AND 500)
);
