-- The apps recognised on a device's web ports (ghostship_proto::apps), as
-- each machine whose host allows `identify` found them: a name from that
-- list, never the device's own words. A port here need not be in
-- network_ports, which holds only the short list the service check tries.
CREATE TABLE network_apps (
    mac       TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    machine   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    port      INTEGER NOT NULL CHECK (port BETWEEN 1 AND 65535),
    app       TEXT NOT NULL,
    last_seen INTEGER NOT NULL,
    PRIMARY KEY (mac, port, machine)
) STRICT, WITHOUT ROWID;
