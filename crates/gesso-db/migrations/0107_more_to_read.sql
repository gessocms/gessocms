-- "More to read" of the blog starter showed the two newest posts below each post.
-- So a new post changed the page of every other one, thousands of files on a
-- large blog. It shows the posts next to each one now: the two before it, and
-- where there are none, those after it.
-- Only the list as the starter made it, in the layout of its own content type and
-- with the newest first. A list that somebody made or changed keeps its meaning,
-- and so does what head office shares: its next update brings its own.
CREATE TEMP TABLE next_to_it AS
WITH trees (id, collection_id, tree, live) AS (
    SELECT id, collection_id, tree_json, 0 FROM pages WHERE page_kind = 'item_template'
    UNION ALL
    SELECT id, collection_id, published_tree_json, 1 FROM pages
     WHERE page_kind = 'item_template' AND published_tree_json IS NOT NULL
)
SELECT t.id, t.live, t.tree, n.fullkey AS at,
       row_number() OVER (PARTITION BY t.id, t.live ORDER BY n.fullkey) AS nth
  FROM trees t JOIN collections c ON c.id = t.collection_id, json_tree(t.tree) n
 WHERE n.key = 'list' AND n.type = 'object' AND n.path LIKE '%.binding'
   AND json_extract(t.tree, n.path || '.collection') = c.slug
   AND json_extract(n.value, '$.limit') = 2
   AND json_array_length(n.value, '$.filter') = 1
   AND json_extract(n.value, '$.filter[0].field') = '$slug'
   AND json_extract(n.value, '$.filter[0].op') = 'ne'
   AND json_extract(n.value, '$.filter[0].value') = '$current'
   AND coalesce(json_type(n.value, '$.sort'), json_type(n.value, '$.offset'),
                json_type(n.value, '$.per_page')) IS NULL
   AND (coalesce(json_array_length(c.settings_json, '$.sort'), 0) = 0
        OR (json_extract(c.settings_json, '$.sort[0].field') = '$published_at'
            AND json_extract(c.settings_json, '$.sort[0].dir') = 'desc'))
   AND NOT EXISTS (SELECT 1 FROM brand_kept k WHERE k.id = t.id);

CREATE TEMP TABLE told AS
WITH RECURSIVE told (id, live, nth, tree) AS (
    SELECT id, live, 1, json_set(json_remove(tree, at || '.filter'), at || '.near', json('true'))
      FROM next_to_it WHERE nth = 1
    UNION ALL
    SELECT t.id, t.live, n.nth,
           json_set(json_remove(t.tree, n.at || '.filter'), n.at || '.near', json('true'))
      FROM told t JOIN next_to_it n ON n.id = t.id AND n.live = t.live AND n.nth = t.nth + 1
)
SELECT id, live, tree FROM told
 WHERE nth = (SELECT max(nth) FROM next_to_it n WHERE n.id = told.id AND n.live = told.live);

-- Nobody edited these layouts, so there is no new revision. A draft that somebody
-- approved or planned stays word for word what they saw.
DROP TRIGGER pages_revision;
DROP TRIGGER pages_unapprove;
UPDATE pages SET tree_json = (SELECT tree FROM told WHERE told.id = pages.id AND live = 0)
 WHERE id IN (SELECT id FROM told WHERE live = 0)
   AND id NOT IN (SELECT target_id FROM approvals WHERE status IN ('approved', 'in_review'))
   AND id NOT IN (SELECT target_id FROM schedules WHERE status = 'pending');
UPDATE pages SET published_tree_json = (SELECT tree FROM told WHERE told.id = pages.id AND live = 1)
 WHERE id IN (SELECT id FROM told WHERE live = 1);
DROP TABLE told;
DROP TABLE next_to_it;
CREATE TRIGGER pages_revision
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json
BEGIN
    UPDATE pages SET revision = OLD.revision + 1 WHERE id = NEW.id;
    INSERT INTO edits (target_kind, target_id, revision, at)
    VALUES ('page', NEW.id, OLD.revision + 1, NEW.updated_at);
    DELETE FROM edits WHERE target_id = NEW.id AND revision <= OLD.revision - 499;
END;
CREATE TRIGGER pages_unapprove
AFTER UPDATE OF site_id, slug, title, tree_json, seo_json, updated_at ON pages
WHEN OLD.site_id IS NOT NEW.site_id OR OLD.slug IS NOT NEW.slug
     OR OLD.title IS NOT NEW.title OR OLD.tree_json IS NOT NEW.tree_json
     OR OLD.seo_json IS NOT NEW.seo_json OR OLD.updated_at IS NOT NEW.updated_at
BEGIN
    UPDATE approvals SET status = 'draft'
    WHERE target_id = NEW.id AND status IN ('approved', 'in_review');
END;
