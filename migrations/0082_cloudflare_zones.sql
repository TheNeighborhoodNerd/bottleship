-- Cloudflare zones beyond the main one (step 48e): another site's domain can
-- be in a zone of its own, in the same Cloudflare account or another one
-- the token can reach. Found when a served name is outside every known
-- zone, and kept so it isn't looked up on every sync. Forgotten with the
-- token.
CREATE TABLE cloudflare_zones (
    zone_id    TEXT PRIMARY KEY NOT NULL CHECK (length(zone_id) <= 64),
    zone_name  TEXT NOT NULL UNIQUE CHECK (length(zone_name) <= 253),
    account_id TEXT NOT NULL CHECK (length(account_id) <= 64),
    found_at   INTEGER NOT NULL
) STRICT;
