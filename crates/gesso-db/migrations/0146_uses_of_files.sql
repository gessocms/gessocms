-- Which document names which file of the library, so that "where is this used"
-- reads a few documents and not all of them. A document is a row of one of the
-- tables below, by its id. What it names is only known after it was read, which
-- the server does later and in small parts. Until then the document is in
-- `file_unread`, and whoever asks reads it as well. See `gesso_db::usage`.
CREATE TABLE file_uses (
    media_id TEXT NOT NULL,
    doc      TEXT NOT NULL,
    PRIMARY KEY (media_id, doc)
) WITHOUT ROWID;
CREATE INDEX file_uses_doc ON file_uses (doc);

-- Every change of a document gets a new number, and none is given twice.
CREATE TABLE file_unread (
    seq INTEGER PRIMARY KEY AUTOINCREMENT,
    doc TEXT NOT NULL UNIQUE
);
INSERT INTO file_unread (doc)
SELECT id FROM pages
UNION SELECT id FROM items
UNION SELECT target_id FROM schedules
UNION SELECT id FROM location_changes
UNION SELECT page_id FROM location_trials
UNION SELECT id FROM fields
UNION SELECT site_id FROM site_appearance
UNION SELECT id FROM sites
UNION SELECT id FROM forms
UNION SELECT extension_id FROM site_extensions
UNION SELECT id FROM review_requests
UNION SELECT id FROM page_templates
UNION SELECT id FROM versions
UNION SELECT id FROM appearance_versions;

-- Not `INSERT OR REPLACE`: what the statement outside says about conflicts would
-- count instead.
CREATE TRIGGER pages_files_made AFTER INSERT ON pages
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER pages_files_changed AFTER UPDATE OF tree_json, seo_json, published_tree_json, published_seo_json, published_at ON pages
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER pages_files_gone AFTER DELETE ON pages
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER items_files_made AFTER INSERT ON items
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER items_files_changed AFTER UPDATE OF data_json, seo_json, published_data_json, published_seo_json, published_at ON items
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER items_files_gone AFTER DELETE ON items
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
-- A plan belongs to its page or item, and a layout on trial to its page. The
-- design of a site has the id of the site.
CREATE TRIGGER schedules_files_made AFTER INSERT ON schedules
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.target_id;
    INSERT INTO file_unread (doc) VALUES (NEW.target_id);
END;
CREATE TRIGGER schedules_files_changed AFTER UPDATE OF snapshot_json, status ON schedules
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.target_id;
    INSERT INTO file_unread (doc) VALUES (NEW.target_id);
END;
CREATE TRIGGER schedules_files_gone AFTER DELETE ON schedules
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.target_id;
    INSERT INTO file_unread (doc) VALUES (OLD.target_id);
END;
CREATE TRIGGER location_changes_files_made AFTER INSERT ON location_changes
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER location_changes_files_changed AFTER UPDATE OF act, back_at ON location_changes
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER location_changes_files_gone AFTER DELETE ON location_changes
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER location_trials_files_made AFTER INSERT ON location_trials
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.page_id;
    INSERT INTO file_unread (doc) VALUES (NEW.page_id);
END;
CREATE TRIGGER location_trials_files_changed AFTER UPDATE OF page_id, tree_json, seo_json ON location_trials
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.page_id;
    INSERT INTO file_unread (doc) VALUES (OLD.page_id);
    DELETE FROM file_unread WHERE doc = NEW.page_id;
    INSERT INTO file_unread (doc) VALUES (NEW.page_id);
END;
CREATE TRIGGER location_trials_files_gone AFTER DELETE ON location_trials
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.page_id;
    INSERT INTO file_unread (doc) VALUES (OLD.page_id);
END;
CREATE TRIGGER fields_files_made AFTER INSERT ON fields
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER fields_files_changed AFTER UPDATE OF options_json ON fields
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER fields_files_gone AFTER DELETE ON fields
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER site_appearance_files_made AFTER INSERT ON site_appearance
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.site_id;
    INSERT INTO file_unread (doc) VALUES (NEW.site_id);
END;
CREATE TRIGGER site_appearance_files_changed AFTER UPDATE OF document ON site_appearance
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.site_id;
    INSERT INTO file_unread (doc) VALUES (NEW.site_id);
END;
CREATE TRIGGER site_appearance_files_gone AFTER DELETE ON site_appearance
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.site_id;
    INSERT INTO file_unread (doc) VALUES (OLD.site_id);
END;
CREATE TRIGGER sites_files_made AFTER INSERT ON sites
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER sites_files_changed AFTER UPDATE OF settings_json ON sites
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER sites_files_gone AFTER DELETE ON sites
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER forms_files_made AFTER INSERT ON forms
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER forms_files_changed AFTER UPDATE OF fields ON forms
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER forms_files_gone AFTER DELETE ON forms
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER site_extensions_files_made AFTER INSERT ON site_extensions
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.extension_id;
    INSERT INTO file_unread (doc) VALUES (NEW.extension_id);
END;
CREATE TRIGGER site_extensions_files_changed AFTER UPDATE OF config_json ON site_extensions
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.extension_id;
    INSERT INTO file_unread (doc) VALUES (NEW.extension_id);
END;
CREATE TRIGGER site_extensions_files_gone AFTER DELETE ON site_extensions
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.extension_id;
    INSERT INTO file_unread (doc) VALUES (OLD.extension_id);
END;
CREATE TRIGGER review_requests_files_made AFTER INSERT ON review_requests
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER review_requests_files_changed AFTER UPDATE OF payload, status ON review_requests
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER review_requests_files_gone AFTER DELETE ON review_requests
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER page_templates_files_made AFTER INSERT ON page_templates
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER page_templates_files_changed AFTER UPDATE OF snapshot_json ON page_templates
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER page_templates_files_gone AFTER DELETE ON page_templates
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER versions_files_made AFTER INSERT ON versions
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER versions_files_changed AFTER UPDATE OF snapshot_json, plan_json ON versions
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER versions_files_gone AFTER DELETE ON versions
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
CREATE TRIGGER appearance_versions_files_made AFTER INSERT ON appearance_versions
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER appearance_versions_files_changed AFTER UPDATE OF document ON appearance_versions
BEGIN
    DELETE FROM file_unread WHERE doc = NEW.id;
    INSERT INTO file_unread (doc) VALUES (NEW.id);
END;
CREATE TRIGGER appearance_versions_files_gone AFTER DELETE ON appearance_versions
BEGIN
    DELETE FROM file_unread WHERE doc = OLD.id;
    DELETE FROM file_uses WHERE doc = OLD.id;
END;
