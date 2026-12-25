-- Racks (S4, Homelable's rack view): a rack of a few units, and what is
-- mounted in it. A mount may be a device Bottleship knows (its state is
-- shown) or only a label (a shelf, a patch panel).
CREATE TABLE network_racks (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    units   INTEGER NOT NULL CHECK (units BETWEEN 2 AND 60),
    made_at INTEGER NOT NULL
) STRICT;

CREATE TABLE network_rack_mounts (
    id       INTEGER PRIMARY KEY,
    rack_id  INTEGER NOT NULL REFERENCES network_racks (id) ON DELETE CASCADE,
    -- The lowest unit it covers (1 is the bottom) and how many it covers.
    start_u  INTEGER NOT NULL CHECK (start_u >= 1),
    height_u INTEGER NOT NULL CHECK (height_u BETWEEN 1 AND 60),
    label    TEXT NOT NULL DEFAULT '' CHECK (length(label) <= 60),
    mac      TEXT CHECK (mac IS NULL OR length(mac) <= 40)
) STRICT;
CREATE INDEX network_rack_mounts_by_rack ON network_rack_mounts (rack_id);
