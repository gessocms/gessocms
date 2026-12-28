-- Two people can write in one text. To put their changes together, the server
-- has to know that the text somebody started from was really the one on their
-- screen: a text that never arrived would look as if the other person had taken
-- it out. JSON: "block field" -> short digests of the text before this write
-- and of the text as it was sent. NULL for writes from before.
ALTER TABLE edits ADD COLUMN texts TEXT;
