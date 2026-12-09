-- Who made each device, as a source names it (step 52, f150): Pi-hole's
-- device table knows the maker from the hardware address.
ALTER TABLE network_seen ADD COLUMN maker TEXT CHECK (maker IS NULL OR length(maker) <= 256);
