-- Graphics cards in a machine's readings (step 49d, f137): a JSON list like
-- disks and temperatures, and the hottest card's temperature in the daily
-- summary.
ALTER TABLE machine_stats ADD COLUMN gpus TEXT NOT NULL DEFAULT '[]';
ALTER TABLE machine_stats_daily ADD COLUMN gpu_temp_max REAL;
