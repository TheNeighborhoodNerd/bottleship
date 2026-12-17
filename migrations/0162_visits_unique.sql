-- Unique visitors (stage 5, task 8): one estimate a day of how many different
-- visitors came. Only the number is kept; no address, code or key ever is.
-- "partial" means part of the day wasn't counted (a restart, or the Visit
-- counts switch changed that day). Deleted after 13 months like the other
-- visit totals.
CREATE TABLE visits_unique (
    day      TEXT PRIMARY KEY NOT NULL CHECK (length(day) = 10),
    visitors INTEGER NOT NULL CHECK (visitors >= 0),
    partial  INTEGER NOT NULL CHECK (partial IN (0, 1))
) STRICT;
