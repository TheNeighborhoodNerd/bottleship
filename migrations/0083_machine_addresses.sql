-- A machine's own addresses, as its Ghostship last said (#81): one per
-- line, empty when it doesn't say. The open-door summary counts only alerts
-- aimed at them.
ALTER TABLE machines ADD COLUMN own_addresses TEXT NOT NULL DEFAULT ''
    CHECK (length(own_addresses) <= 2048);
