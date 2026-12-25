-- Why a check failed (Status, 0.0.5): a short code Bottleship wrote itself
-- ('no_answer', 'status:503', 'word_missing', 'health_said', 'answered',
-- 'dns_mismatch'), never words or addresses from the app, so nothing secret
-- is kept. Empty for checks that passed and for checks made before this.
ALTER TABLE uptime_checks ADD COLUMN reason TEXT
    CHECK (reason IS NULL OR length(reason) BETWEEN 1 AND 24);

-- When the certificate of each https check runs out, asked at most once a
-- day. `not_after` is empty when it couldn't be read (no answer, not https).
CREATE TABLE check_certificates (
    address    TEXT PRIMARY KEY NOT NULL,
    not_after  INTEGER,
    checked_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
