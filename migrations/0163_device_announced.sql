-- What a device says it is over multicast DNS (Scanopy port, P1), as a
-- machine's Ghostship heard it: a comma list of fixed words such as
-- 'printer' or 'cast' (ghostship_proto::kinds::KINDS). NULL when the source
-- didn't say (a router's own record, or a machine that doesn't sweep).
ALTER TABLE network_seen ADD COLUMN announced TEXT;
