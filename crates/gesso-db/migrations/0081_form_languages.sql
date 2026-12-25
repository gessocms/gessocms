-- What the forms of a site say in its other languages, by language: the name,
-- and the label and the options of each field. Answers stay in the words of the
-- form itself, so that all messages can be read together.
ALTER TABLE forms ADD COLUMN words TEXT NOT NULL DEFAULT '{}'
    CHECK (json_valid(words) AND json_type(words) = 'object');
