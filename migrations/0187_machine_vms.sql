-- The virtual machines on each libvirt host (Scanopy port, S4), as its
-- Ghostship listed them over libvirt's read-only socket: one row per machine,
-- replaced whole by each report. Checked text only
-- (ghostship_proto::vms::checked). `macs` is the network cards' hardware
-- addresses, lowercase and comma-separated, which is how a machine is joined
-- to the device it shows up as on the network. Gone with the machine, or
-- when it stops allowing `vms`.
CREATE TABLE machine_vms (
    machine    TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    name       TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    state      TEXT NOT NULL CHECK (state IN
                   ('running', 'paused', 'shutting_down', 'stopped', 'crashed', 'suspended', 'unknown')),
    cpus       INTEGER NOT NULL CHECK (cpus BETWEEN 0 AND 4096),
    memory_mib INTEGER NOT NULL CHECK (memory_mib >= 0),
    macs       TEXT NOT NULL DEFAULT '' CHECK (length(macs) <= 8 * 18),
    seen       INTEGER NOT NULL,
    PRIMARY KEY (machine, name)
) STRICT;
