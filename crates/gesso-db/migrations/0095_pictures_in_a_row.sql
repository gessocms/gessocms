-- The first program put each picture that has a WebP copy into an element of its
-- own, which took the height of the row it stands in and got smaller with it. The
-- picture kept its shape. That element is gone from the layout since, as it never
-- was on the canvas, so the picture itself would be pulled as high as the row, and
-- large ones beside each other would run past the page. Pages from then say what
-- they looked like: a picture in a row without a height starts at the top, and it
-- may get smaller.
-- Only when this upgrade is the one that comes from the first program, whose newest
-- step was 25. Whatever was published since looks as it did, and also a site that
-- a later program made a moment ago: that one has steps that come after this.
CREATE TEMP TABLE from_the_first AS
    SELECT 1 AS yes FROM _sqlx_migrations
     WHERE version = 26 AND installed_on > datetime('now', '-1 hour')
       AND NOT EXISTS (SELECT 1 FROM _sqlx_migrations WHERE version > 95);

CREATE TEMP TABLE rows_of_pictures AS
WITH trees (id, tree, live) AS (
    SELECT id, tree_json, 0 FROM pages WHERE EXISTS (SELECT 1 FROM from_the_first)
    UNION ALL
    SELECT id, published_tree_json, 1 FROM pages
     WHERE published_tree_json IS NOT NULL AND EXISTS (SELECT 1 FROM from_the_first)
),
pictures (id, live, tree, at, own, box) AS (
    SELECT t.id, t.live, t.tree, n.fullkey, json_extract(n.value, '$.style'),
           json_extract(t.tree, substr(n.path, 1, length(n.path) - length('.children')) || '.style')
      FROM trees t, json_tree(t.tree) n
     WHERE n.type = 'object' AND n.path LIKE '%.children'
       AND json_extract(n.value, '$.kind') = 'image'
)
SELECT id, live, tree, at, own, more, row_number() OVER (PARTITION BY id, live ORDER BY at) AS nth
  FROM (SELECT id, live, tree, at, coalesce(own, '{}') AS own,
               -- A null leaves its key out.
               json_patch('{}', json_object(
                   'align-self', iif(
                       coalesce(json_extract(box, '$."align-items"'), json_extract(box, '$.alignItems'), 'stretch')
                           IN ('stretch', 'normal')
                       -- Elsewhere the row lines them up in another way.
                       AND box NOT LIKE '%:align-items"%' AND box NOT LIKE '%:alignItems"%'
                       -- These were told how to fill their place.
                       AND NOT EXISTS (SELECT 1 FROM json_each(coalesce(own, '{}'))
                                        WHERE key IN ('height', 'align-self', 'alignSelf', 'object-fit', 'objectFit')),
                       'flex-start', NULL),
                   'min-width', iif(
                       NOT EXISTS (SELECT 1 FROM json_each(coalesce(own, '{}'))
                                    WHERE key IN ('min-width', 'minWidth')),
                       '0', NULL))) AS more
          FROM pictures
         WHERE json_extract(box, '$.display') IN ('flex', 'inline-flex')
           AND coalesce(json_extract(box, '$."flex-direction"'), json_extract(box, '$.flexDirection'), 'row')
               NOT LIKE 'column%')
 WHERE more <> '{}';

CREATE TEMP TABLE told AS
WITH RECURSIVE told (id, live, nth, tree) AS (
    SELECT id, live, 1, json_set(tree, at || '.style', json(json_patch(own, more)))
      FROM rows_of_pictures WHERE nth = 1
    UNION ALL
    SELECT t.id, t.live, r.nth, json_set(t.tree, r.at || '.style', json(json_patch(r.own, r.more)))
      FROM told t JOIN rows_of_pictures r ON r.id = t.id AND r.live = t.live AND r.nth = t.nth + 1
)
SELECT id, live, tree FROM told
 WHERE nth = (SELECT max(nth) FROM rows_of_pictures r WHERE r.id = told.id AND r.live = told.live);

-- Nobody edited these pages, so there is no new revision. A draft that somebody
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
DROP TABLE rows_of_pictures;
DROP TABLE from_the_first;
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
