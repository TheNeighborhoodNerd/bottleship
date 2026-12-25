-- A name and an archive mark for a drive a host reports (Hosts > Drives).
-- A drive is its host, its device and its model together, so a swapped
-- drive starts fresh. An archived drive is left out of the lists and raises
-- no alert (a drive that was taken out and will not come back). Gone with
-- the machine.
CREATE TABLE machine_drive_notes (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    device     TEXT NOT NULL CHECK (length(device) <= 100),
    model      TEXT NOT NULL CHECK (length(model) <= 100),
    label      TEXT NOT NULL CHECK (length(label) <= 60),
    archived   INTEGER NOT NULL CHECK (archived IN (0, 1)),
    PRIMARY KEY (machine_id, device, model)
) STRICT;
