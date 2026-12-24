-- The newest answer to a form that somebody has seen, so that the menu can say
-- how many are new. What is there already counts as seen.
CREATE TABLE messages_seen (
    user_id       TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    site_id       TEXT NOT NULL REFERENCES sites(id) ON DELETE CASCADE,
    submission_id INTEGER NOT NULL,
    PRIMARY KEY (user_id, site_id)
) WITHOUT ROWID;
INSERT INTO messages_seen (user_id, site_id, submission_id)
    SELECT u.id, f.site_id, max(s.id)
    FROM form_submissions s JOIN forms f ON f.id = s.form_id JOIN users u
    GROUP BY u.id, f.site_id;
