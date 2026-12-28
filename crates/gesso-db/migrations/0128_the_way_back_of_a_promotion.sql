-- A release that went online holds what its way back needs, and it goes with the
-- release. A promotion that came with it keeps that from now on, so that it can
-- still be taken back.
ALTER TABLE promotions ADD COLUMN went TEXT CHECK (went IS NULL OR json_valid(went));
