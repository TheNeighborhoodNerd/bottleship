-- Invites P4: the address people open an app at, for a connection that has
-- no gate (a Jellyfin on the home network, say). The join page shows it
-- instead of nothing; Bottleship itself never connects to it. NULL: none.
-- Additive: no row is deleted or rebuilt, so no foreign key is touched.
ALTER TABLE app_connections ADD COLUMN public_address TEXT;
