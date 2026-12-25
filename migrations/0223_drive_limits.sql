-- A limit an admin set for one SMART reading of one drive (#593): up to that
-- count the drive is not marked or alerted on for it, so a known and stable
-- fault stops asking for attention. A drive is its host, device and model
-- (as in machine_drive_notes); no serial number is ever kept, so the count
-- and the hours it had run are kept too, and tell a swapped twin apart.
-- Gone with the machine.
CREATE TABLE machine_drive_limits (
    machine_id   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    device       TEXT NOT NULL CHECK (length(device) <= 100),
    model        TEXT NOT NULL CHECK (length(model) <= 100),
    -- An ATA attribute's number with no name, or 0 and an NVMe reading's name.
    attribute_id INTEGER NOT NULL,
    name         TEXT NOT NULL CHECK (length(name) <= 40),
    most         INTEGER NOT NULL CHECK (most > 0),
    count_then   INTEGER NOT NULL,
    hours_then   INTEGER NOT NULL,
    reason       TEXT NOT NULL CHECK (length(reason) BETWEEN 1 AND 200),
    set_by       INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    set_at       INTEGER NOT NULL,
    PRIMARY KEY (machine_id, device, model, attribute_id, name)
) STRICT;
