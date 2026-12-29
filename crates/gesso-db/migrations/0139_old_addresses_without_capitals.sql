-- Old addresses near a page are looked up without regard to capitals, for a
-- disk that does not tell them apart. An import can bring thousands of them.
CREATE INDEX redirects_lower ON redirects (site_id, lower(source), source);
-- SQLite makes only the letters of ASCII small.
CREATE INDEX redirects_other_letters ON redirects (site_id, source)
    WHERE source GLOB '*[^ -~]*';
