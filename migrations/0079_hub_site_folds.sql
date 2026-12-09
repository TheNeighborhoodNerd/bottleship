-- Which site groups an admin left open in the settings menu (step 48a). One
-- row per admin and site; a site without a row follows the default (the one
-- being edited is always open). Both sides cascade, so removing an account or
-- a site cleans up.
CREATE TABLE hub_site_folds (
    account_id  INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    hub_site_id INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    open        INTEGER NOT NULL CHECK (open IN (0, 1)),
    PRIMARY KEY (account_id, hub_site_id)
) STRICT;
