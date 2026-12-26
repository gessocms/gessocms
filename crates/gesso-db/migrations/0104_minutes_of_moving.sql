-- How long people were busy with an import before it ran: the time between two
-- of their choices, breaks left out. What they changed afterwards is in `edits`.
ALTER TABLE import_jobs ADD COLUMN work_ms INTEGER NOT NULL DEFAULT 0 CHECK (work_ms >= 0);
ALTER TABLE import_jobs ADD COLUMN worked_at INTEGER;
