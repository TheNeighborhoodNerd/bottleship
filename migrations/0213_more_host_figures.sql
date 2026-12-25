-- The 5 and 15 minute load averages and the file cache in each reading
-- (the Hosts gap list). Ghostship has always sent all three
-- load averages; only the 1 minute one was kept. NULL means "not sent": a
-- reading made before this, or by an older Ghostship, has none, and the
-- charts leave those lines out. Disk busy time and wait ride in the existing
-- disk_io list, so they need no column.
ALTER TABLE machine_stats ADD COLUMN load5 REAL;
ALTER TABLE machine_stats ADD COLUMN load15 REAL;
ALTER TABLE machine_stats ADD COLUMN memory_cache INTEGER;
