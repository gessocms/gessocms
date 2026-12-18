-- Presence means the site owner enabled anonymous page measurements.
CREATE TABLE metric_sites (
    site_id TEXT PRIMARY KEY NOT NULL REFERENCES sites(id) ON DELETE CASCADE
);
CREATE TABLE page_measurements (
    site_id TEXT NOT NULL REFERENCES metric_sites(site_id) ON DELETE CASCADE,
    view_id TEXT NOT NULL,
    day INTEGER NOT NULL,
    viewed INTEGER NOT NULL DEFAULT 0,
    lcp REAL,
    inp REAL,
    cls REAL,
    PRIMARY KEY(site_id, view_id)
) WITHOUT ROWID;
CREATE INDEX measurement_days ON page_measurements(site_id, day);
