-- Ghostship-gated menus (stage 3, task 5): admins who chose "Not now" on the
-- "Pair a machine" card on Overview. It never comes back for them on its own.
CREATE TABLE ghostship_card_hidden (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    at         INTEGER NOT NULL
) STRICT;
