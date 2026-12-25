-- A drive's SMART attributes over time (Hosts > Drives > details): one
-- snapshot a drive an hour, as its Ghostship sent them, kept for 90 days. The
-- readings themselves (machine_stats.drives) carry no attributes, to stay
-- small. Gone with the machine.
CREATE TABLE machine_drive_attributes (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    device     TEXT NOT NULL CHECK (length(device) <= 100),
    model      TEXT NOT NULL CHECK (length(model) <= 100),
    hour       INTEGER NOT NULL,
    attributes TEXT NOT NULL,
    PRIMARY KEY (machine_id, device, model, hour)
) STRICT;
