-- Containers C3: which machine and account each Ghostship runs as, so the
-- Stacks tabs can group several rootless Ghostships on one machine. NULL
-- for an older Ghostship (it stands alone, as before).
ALTER TABLE machines ADD COLUMN seat_host TEXT CHECK (seat_host IS NULL OR length(seat_host) = 16);
ALTER TABLE machines ADD COLUMN seat_account TEXT CHECK (seat_account IS NULL OR length(seat_account) <= 32);
ALTER TABLE machines ADD COLUMN seat_rootless INTEGER CHECK (seat_rootless IS NULL OR seat_rootless IN (0, 1));
