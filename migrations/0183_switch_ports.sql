-- S2: which hardware addresses a switch learned on which port, read over SNMP
-- by a machine's Ghostship (allow word `snmp`). Only what the switch said: its
-- name, the port's name, the address, the switch the port leads to when LLDP
-- heard one (then the address is only somewhere beyond it), and how many
-- addresses were on that port. Never a community.
CREATE TABLE switch_macs (
    machine   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    switch    TEXT NOT NULL CHECK (length(switch) <= 64),
    port      TEXT NOT NULL CHECK (length(port) <= 64),
    mac       TEXT NOT NULL CHECK (length(mac) = 17),
    neighbour TEXT CHECK (neighbour IS NULL OR length(neighbour) <= 64),
    on_port   INTEGER NOT NULL CHECK (on_port >= 1),
    seen      INTEGER NOT NULL,
    PRIMARY KEY (machine, switch, port, mac)
) STRICT;
CREATE INDEX switch_macs_by_mac ON switch_macs (mac);
