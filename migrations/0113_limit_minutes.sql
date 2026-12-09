-- How long a reading must stay over its limit before it alerts, in
-- minutes, for the kinds that are held (temperature, processor, memory,
-- load, network). 0 means the standard time.
ALTER TABLE machine_limits ADD COLUMN minutes INTEGER NOT NULL DEFAULT 0 CHECK (minutes >= 0 AND minutes <= 60);
