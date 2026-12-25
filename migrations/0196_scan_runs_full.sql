-- A full scan run (P3 Scan): the service check followed the sweep and names.
-- Only a run asked with "Full scan" can be one; older runs are light.
ALTER TABLE scan_runs ADD COLUMN full INTEGER NOT NULL DEFAULT 0 CHECK (full IN (0, 1));
