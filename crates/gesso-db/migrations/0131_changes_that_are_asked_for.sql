-- A change without a draft that somebody asks for: by when it is needed, which
-- earlier request it corrects, and whether it came back to whoever asked and
-- still waits for them to say what becomes of it.
ALTER TABLE review_requests ADD COLUMN due_on TEXT;
ALTER TABLE review_requests ADD COLUMN corrects TEXT
    REFERENCES review_requests(id) ON DELETE SET NULL;
ALTER TABLE review_requests ADD COLUMN came_back INTEGER NOT NULL DEFAULT 0
    CHECK (came_back IN (0, 1));
CREATE INDEX review_requests_back ON review_requests(requested_by) WHERE came_back = 1;
CREATE INDEX review_requests_corrects ON review_requests(corrects) WHERE corrects IS NOT NULL;

-- Somebody else approved this very day. Another day needs another approval.
ALTER TABLE end_dates ADD COLUMN agreed INTEGER NOT NULL DEFAULT 0 CHECK (agreed IN (0, 1));
