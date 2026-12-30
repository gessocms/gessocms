-- What a collection and its fields say shows on many pages, and without an
-- address its items have none at all. Before, the log did not have that: when
-- the server went down between such a change and its publish, visitors got the
-- old pages once more after the start. A publish looks at everything after
-- these changes anyway, so the log needs no kind of its own for them.
CREATE TRIGGER collections_log_made AFTER INSERT ON collections
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
-- Their order is one of the editor only.
CREATE TRIGGER collections_log_changed AFTER UPDATE ON collections
WHEN (OLD.name, OLD.slug, OLD.route, OLD.template_page_id, OLD.title_field, OLD.singular_name,
      OLD.description, OLD.settings_json)
 IS NOT (NEW.name, NEW.slug, NEW.route, NEW.template_page_id, NEW.title_field, NEW.singular_name,
         NEW.description, NEW.settings_json)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
CREATE TRIGGER collections_log_gone AFTER DELETE ON collections
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;

CREATE TRIGGER fields_log_made AFTER INSERT ON fields
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
CREATE TRIGGER fields_log_changed AFTER UPDATE ON fields
WHEN (OLD.collection_id, OLD.name, OLD.key, OLD.type, OLD.required, OLD.position, OLD.help,
      OLD.options_json)
 IS NOT (NEW.collection_id, NEW.name, NEW.key, NEW.type, NEW.required, NEW.position, NEW.help,
         NEW.options_json)
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
CREATE TRIGGER fields_log_gone AFTER DELETE ON fields
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
