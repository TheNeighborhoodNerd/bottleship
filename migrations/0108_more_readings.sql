-- Swap, network speed and disk speed in each reading (the readings Beszel
-- shows and Ghostship didn't yet). Speeds are JSON lists as Ghostship sent
-- them, capped on the way in; readings made before this have none.
ALTER TABLE machine_stats ADD COLUMN swap_used INTEGER NOT NULL DEFAULT 0;
ALTER TABLE machine_stats ADD COLUMN swap_total INTEGER NOT NULL DEFAULT 0;
ALTER TABLE machine_stats ADD COLUMN network TEXT NOT NULL DEFAULT '[]';
ALTER TABLE machine_stats ADD COLUMN disk_io TEXT NOT NULL DEFAULT '[]';
-- Each running container's processor, memory and network use.
ALTER TABLE machine_stats ADD COLUMN container_usage TEXT NOT NULL DEFAULT '[]';
