-- How each person likes the network map drawn (#591): the tree, or rings
-- around the router. No row is the tree.
CREATE TABLE account_map_layout (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    layout     TEXT NOT NULL CHECK (layout IN ('tree', 'rings'))
) STRICT;
