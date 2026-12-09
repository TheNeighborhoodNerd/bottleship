-- How a machine's Ghostship learned a device's name (step 52, f150): from
-- multicast DNS ('mdns') or the home DNS server's reverse name ('ptr').
-- NULL for a source's own record (a router, a controller, Pi-hole). The
-- Network page uses it to pick the name to show and to say where it's from.
ALTER TABLE network_seen ADD COLUMN name_from TEXT CHECK (name_from IS NULL OR name_from IN ('mdns', 'ptr'));
