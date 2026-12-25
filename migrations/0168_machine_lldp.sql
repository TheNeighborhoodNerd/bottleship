-- Which switch port each machine is plugged into (Scanopy port, P5), as its
-- Ghostship's local lldpd heard: one row per neighbour, replaced whole by
-- each report. Plain short text only (ghostship_proto::lldp::checked). Gone
-- with the machine, or when it stops allowing `lldp`.
CREATE TABLE machine_lldp (
    machine          TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    interface        TEXT NOT NULL CHECK (length(interface) BETWEEN 1 AND 64),
    switch           TEXT CHECK (switch IS NULL OR length(switch) <= 64),
    switch_mac       TEXT CHECK (switch_mac IS NULL OR length(switch_mac) = 17),
    port             TEXT CHECK (port IS NULL OR length(port) <= 64),
    port_description TEXT CHECK (port_description IS NULL OR length(port_description) <= 64),
    seen             INTEGER NOT NULL
) STRICT;
CREATE INDEX machine_lldp_machine ON machine_lldp (machine);
