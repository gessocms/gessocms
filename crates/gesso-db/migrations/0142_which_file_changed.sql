-- The log says which file of the library changed, so that a publish looks only at
-- the pages that show it. Before, every change of a file meant: look at everything.
-- A check on a column cannot be changed in place, so the table is built again. Its
-- rows stay: whoever knew one of them still knows it. Triggers of other tables name
-- it, so it keeps its name all the time instead of getting it back at the end.
CREATE TABLE live_log_kept AS SELECT seq, kind, id, was, mark FROM live_log;
DROP TABLE live_log;
CREATE TABLE live_log (
    seq  INTEGER PRIMARY KEY AUTOINCREMENT,
    -- 'item', 'page': one that visitors see, or saw.
    -- 'file': a file of the library has another alt text or name.
    -- 'copies': a file has other captions, or other sizes, or is gone.
    -- 'all': look at everything. Nothing before it is kept.
    -- Whoever reads a kind that it does not know looks at everything too.
    kind TEXT NOT NULL,
    id   TEXT NOT NULL DEFAULT '',
    -- The date of an item before, by which lists have it. NULL when it was not
    -- online.
    was  INTEGER,
    mark TEXT NOT NULL DEFAULT (lower(hex(randomblob(8))))
);
INSERT INTO live_log SELECT seq, kind, id, was, mark FROM live_log_kept ORDER BY seq;
DROP TABLE live_log_kept;

CREATE TRIGGER live_log_short AFTER INSERT ON live_log WHEN NEW.kind <> 'all'
BEGIN
    DELETE FROM live_log WHERE seq <= NEW.seq - 500;
END;

CREATE TRIGGER live_log_all AFTER INSERT ON live_log WHEN NEW.kind = 'all'
BEGIN
    DELETE FROM live_log WHERE seq < NEW.seq;
END;

DROP TRIGGER media_log_changed;
CREATE TRIGGER media_log_described AFTER UPDATE OF alt, original_name ON media
WHEN OLD.alt IS NOT NEW.alt OR OLD.original_name IS NOT NEW.original_name
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('file', NEW.id);
END;
CREATE TRIGGER media_log_changed
AFTER UPDATE OF id, kind, mime, ext, bytes, width, height, duration_ms ON media
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;

DROP TRIGGER media_log_gone;
CREATE TRIGGER media_log_gone AFTER DELETE ON media
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('copies', OLD.id);
END;

-- What goes together with its file has nothing to add to that.
DROP TRIGGER media_variants_log_gone;
CREATE TRIGGER media_variants_log_gone AFTER DELETE ON media_variants
WHEN EXISTS (SELECT 1 FROM media WHERE id = OLD.media_id)
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('copies', OLD.media_id);
END;

DROP TRIGGER media_captions_log_made;
CREATE TRIGGER media_captions_log_made AFTER INSERT ON media_captions
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('copies', NEW.video_id);
END;

DROP TRIGGER media_captions_log_gone;
CREATE TRIGGER media_captions_log_gone AFTER DELETE ON media_captions
WHEN EXISTS (SELECT 1 FROM media WHERE id = OLD.video_id)
BEGIN
    INSERT INTO live_log (kind, id) VALUES ('copies', OLD.video_id);
END;
