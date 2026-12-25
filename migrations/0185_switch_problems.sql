-- S6: why a switch a machine's Ghostship was told to read over SNMP could not
-- be read, in one of four reasons Bottleship turns into words and one fix.
-- Replaced at every answer, so a switch that recovers is cleared.
CREATE TABLE switch_problems (
    machine TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    switch  TEXT NOT NULL CHECK (length(switch) <= 64),
    reason  TEXT NOT NULL CHECK (reason IN ('no_answer', 'error', 'slow', 'empty')),
    seen    INTEGER NOT NULL,
    PRIMARY KEY (machine, switch)
) STRICT;
