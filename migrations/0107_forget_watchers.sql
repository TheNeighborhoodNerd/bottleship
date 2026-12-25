-- #396: lines saved before admins-only words existed carry who is watching
-- or connected, with no copy for everyone else. Forget them, so nobody but
-- an admin is shown those names; the next read fills them in again.
UPDATE connection_reads SET result = NULL
 WHERE kind IN ('jellyfin', 'plex', 'tracearr', 'warpgate');
UPDATE widgets SET result = NULL
 WHERE service IN ('jellyfin', 'plex', 'tracearr', 'warpgate');
