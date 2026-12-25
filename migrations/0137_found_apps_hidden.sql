-- Apps the admin chose not to be offered again on App connections (#522):
-- one app on one machine at one address. Gone with its machine.
CREATE TABLE found_hidden (
    machine   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind      TEXT NOT NULL,
    host_port TEXT NOT NULL,
    PRIMARY KEY (machine, kind, host_port)
) STRICT;
