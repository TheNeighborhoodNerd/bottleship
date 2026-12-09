-- Step 44d: each admin's choice of map layout.
CREATE TABLE network_layouts (
    account INTEGER PRIMARY KEY NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    layout  TEXT NOT NULL CHECK (layout IN ('uplink', 'kind', 'place'))
) STRICT;
