-- What a ping can carry besides "it ran": the job's exit code (a ping at
-- /heartbeat/<secret>/<number>), a run ID (?rid=…) that pairs a start with its
-- finish when runs overlap, and a short plain text (the body of a POST: the
-- end of a log, say). The text is kept as text only and never logged.
ALTER TABLE heartbeat_pings ADD COLUMN exit_code INTEGER
    CHECK (exit_code IS NULL OR exit_code BETWEEN 0 AND 255);
ALTER TABLE heartbeat_pings ADD COLUMN rid TEXT CHECK (rid IS NULL OR length(rid) <= 40);
ALTER TABLE heartbeat_pings ADD COLUMN note TEXT NOT NULL DEFAULT '' CHECK (length(note) <= 4000);
