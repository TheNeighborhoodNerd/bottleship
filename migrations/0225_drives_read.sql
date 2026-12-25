-- How the file with a host's drive health was when a reading was made (read,
-- stale, missing or unreadable, and how many drives were left out), as the
-- JSON Ghostship sent. NULL: an older Ghostship, or a host that gives no
-- drive health. While it is not read, the reading keeps the drives as they
-- were last read.
ALTER TABLE machine_stats ADD COLUMN drives_read TEXT CHECK (drives_read IS NULL OR json_valid(drives_read));
