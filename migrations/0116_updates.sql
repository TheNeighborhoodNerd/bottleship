-- How many package updates were waiting at the reading (-1: the machine
-- doesn't say), and how many of those were security updates.
ALTER TABLE machine_stats ADD COLUMN updates_count INTEGER NOT NULL DEFAULT -1 CHECK (updates_count >= -1 AND updates_count <= 100000);
ALTER TABLE machine_stats ADD COLUMN updates_security INTEGER NOT NULL DEFAULT 0 CHECK (updates_security >= 0 AND updates_security <= 100000);
