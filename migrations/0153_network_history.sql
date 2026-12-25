-- Network history (2026-12-12): so a disconnect can be found afterwards.
-- How many days to keep (0: nothing is recorded), when a device or the
-- internet went away or came back, and one reading of each link's rate per
-- look (every five minutes). Kept on this server only; an admin chooses how
-- long, and can forget it all.
ALTER TABLE network_settings
    ADD COLUMN history_days INTEGER NOT NULL DEFAULT 0
        CHECK (history_days BETWEEN 0 AND 365);

CREATE TABLE network_events (
    id   INTEGER PRIMARY KEY NOT NULL,
    at   INTEGER NOT NULL,
    -- A device's hardware address, or 'internet' for the line to the world.
    mac  TEXT NOT NULL CHECK (length(mac) <= 64),
    kind TEXT NOT NULL CHECK (kind IN ('offline', 'online'))
) STRICT;
CREATE INDEX network_events_at ON network_events (at);
CREATE INDEX network_events_mac ON network_events (mac, id);

CREATE TABLE network_samples (
    -- The look's time, rounded down to its five minutes.
    at   INTEGER NOT NULL,
    mac  TEXT NOT NULL CHECK (length(mac) <= 64),
    -- Bytes a second on the link the device hangs from.
    down INTEGER NOT NULL CHECK (down >= 0),
    up   INTEGER NOT NULL CHECK (up >= 0),
    PRIMARY KEY (at, mac)
) STRICT, WITHOUT ROWID;
