-- The service check (step 52, f152): which of a fixed list of TCP ports each
-- device answered on, as each Ghostship machine found it. Gone with the
-- device or the machine; a port not seen for 7 days is forgotten.
CREATE TABLE network_ports (
    mac        TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    machine    TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    port       INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    first_seen INTEGER NOT NULL,
    last_seen  INTEGER NOT NULL,
    PRIMARY KEY (mac, port, machine)
) STRICT;
