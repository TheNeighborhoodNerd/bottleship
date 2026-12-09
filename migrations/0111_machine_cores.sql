-- How many processor cores the machine had at each reading, so its load can
-- be told as a share of them.
ALTER TABLE machine_stats ADD COLUMN cores INTEGER NOT NULL DEFAULT 0;

-- Each core's busy share at the reading (JSON, capped when kept).
ALTER TABLE machine_stats ADD COLUMN cpu_cores TEXT NOT NULL DEFAULT '[]' CHECK (length(cpu_cores) <= 4000);

-- Fans' speeds and batteries' charge at the reading (JSON, capped when kept).
ALTER TABLE machine_stats ADD COLUMN fans TEXT NOT NULL DEFAULT '[]' CHECK (length(fans) <= 4000);
ALTER TABLE machine_stats ADD COLUMN batteries TEXT NOT NULL DEFAULT '[]' CHECK (length(batteries) <= 4000);
