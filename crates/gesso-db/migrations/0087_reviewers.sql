-- Whom somebody asked for a review, of a draft or of a release. Nobody named
-- means everybody who may approve.
CREATE TABLE asked_reviewers (
    about   TEXT NOT NULL,                  -- id of a page, an item or a release
    user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    PRIMARY KEY (about, user_id)
) WITHOUT ROWID;
-- The day the review is needed by, as 2031-05-01 on the calendar of the site.
ALTER TABLE approvals ADD COLUMN due_on TEXT;
ALTER TABLE releases ADD COLUMN due_on TEXT;

-- What a draft said when it was approved last, to show what changed since.
CREATE TABLE approved_drafts (
    target_id     TEXT PRIMARY KEY,
    snapshot_json TEXT NOT NULL CHECK (json_valid(snapshot_json)),
    by            TEXT REFERENCES users(id) ON DELETE SET NULL,
    at            INTEGER NOT NULL
);
CREATE TRIGGER approvals_gone AFTER DELETE ON approvals
BEGIN
    DELETE FROM asked_reviewers WHERE about = OLD.target_id;
END;
CREATE TRIGGER releases_gone AFTER DELETE ON releases
BEGIN
    DELETE FROM asked_reviewers WHERE about = OLD.id;
END;
CREATE TRIGGER pages_deleted_approved AFTER DELETE ON pages
BEGIN
    DELETE FROM approved_drafts WHERE target_id = OLD.id;
END;
CREATE TRIGGER items_deleted_approved AFTER DELETE ON items
BEGIN
    DELETE FROM approved_drafts WHERE target_id = OLD.id;
END;
