-- Each container's disk speed (bytes read and written a second), summed like
-- its network: only readings that carried block counts add to the sums and
-- are counted in disk_readings. Rows made before this have 0 readings, so
-- they say "not reported", not "no disk use".
ALTER TABLE container_minutes ADD COLUMN disk_read_sum INTEGER NOT NULL DEFAULT 0 CHECK (disk_read_sum >= 0);
ALTER TABLE container_minutes ADD COLUMN disk_write_sum INTEGER NOT NULL DEFAULT 0 CHECK (disk_write_sum >= 0);
ALTER TABLE container_minutes ADD COLUMN disk_readings INTEGER NOT NULL DEFAULT 0 CHECK (disk_readings >= 0);
ALTER TABLE container_hours ADD COLUMN disk_read_sum INTEGER NOT NULL DEFAULT 0 CHECK (disk_read_sum >= 0);
ALTER TABLE container_hours ADD COLUMN disk_write_sum INTEGER NOT NULL DEFAULT 0 CHECK (disk_write_sum >= 0);
ALTER TABLE container_hours ADD COLUMN disk_readings INTEGER NOT NULL DEFAULT 0 CHECK (disk_readings >= 0);
ALTER TABLE container_days ADD COLUMN disk_read_sum INTEGER NOT NULL DEFAULT 0 CHECK (disk_read_sum >= 0);
ALTER TABLE container_days ADD COLUMN disk_write_sum INTEGER NOT NULL DEFAULT 0 CHECK (disk_write_sum >= 0);
ALTER TABLE container_days ADD COLUMN disk_readings INTEGER NOT NULL DEFAULT 0 CHECK (disk_readings >= 0);
