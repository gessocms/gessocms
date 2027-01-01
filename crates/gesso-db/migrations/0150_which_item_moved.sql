-- Of items in an order by hand, the log names those that have another place now.
-- The others keep their order among each other, so the lists with the moved ones
-- are all that can be different. In another collection an item is a new one: for
-- that everything is looked at, as before.
DROP TRIGGER items_log_moved;
CREATE TRIGGER items_log_moved AFTER UPDATE OF position ON items
WHEN NEW.published_at IS NOT NULL AND OLD.position IS NOT NEW.position
BEGIN
    INSERT INTO live_log (kind, id, was) VALUES ('item', NEW.id, NEW.first_published_at);
END;
CREATE TRIGGER items_log_elsewhere AFTER UPDATE OF collection_id ON items
WHEN NEW.published_at IS NOT NULL AND OLD.collection_id IS NOT NEW.collection_id
BEGIN
    INSERT INTO live_log (kind) VALUES ('all');
END;
