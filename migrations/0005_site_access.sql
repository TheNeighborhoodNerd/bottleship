-- Who can see each hosted website, its place in the menu (f25, f42), and
-- the account changes the owner asked for on 2026-11-12.
--
-- This replaces an earlier, never-released 0005 that stored text pages on
-- Bottleship's own address (a misreading of f25). A data folder made by that
-- branch must be deleted and started again.
--
-- All times are whole seconds since 1970 (UTC).

-- ----- accounts -------------------------------------------------------------

-- Set when an admin makes an account by hand: the person must choose their
-- own password the first time they sign in.
ALTER TABLE accounts ADD COLUMN must_change_password INTEGER NOT NULL DEFAULT 0
    CHECK (must_change_password IN (0, 1));

-- THE admin: the person who installed Bottleship. Other admins can do everything
-- else, but can't remove this account or take its admin rights away.
ALTER TABLE accounts ADD COLUMN owner INTEGER NOT NULL DEFAULT 0
    CHECK (owner IN (0, 1));

UPDATE accounts SET owner = 1
WHERE id = (SELECT MIN(id) FROM accounts WHERE role = 'admin');

-- ----- websites in the menu ---------------------------------------------------

-- Who may open the site, at its own address:
--   'everyone'  anyone, signed in or not
--   'signed_in' anyone with an account
--   'groups'    members of the groups in site_groups
--   'admins'    admins only (where a new site starts)
-- Admins may always open every site.
ALTER TABLE sites ADD COLUMN visibility TEXT NOT NULL DEFAULT 'admins'
    CHECK (visibility IN ('everyone', 'signed_in', 'groups', 'admins'));

-- Where the site sits in the menu, lowest first.
ALTER TABLE sites ADD COLUMN position INTEGER NOT NULL DEFAULT 0;

-- Left out of the menu. Who may open the site still follows `visibility`.
ALTER TABLE sites ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0
    CHECK (hidden IN (0, 1));

UPDATE sites SET position = id;

CREATE TABLE site_groups (
    site_id  INTEGER NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    PRIMARY KEY (site_id, group_id)
) STRICT, WITHOUT ROWID;

-- A private site lives on its own address, where Bottleship's login cookie is
-- (deliberately) never sent. To let a signed-in person in, Bottleship hands the
-- browser a one-time ticket on its own address, and the site swaps it for a
-- pass cookie of its own. Only fingerprints are stored.
--
-- A pass belongs to one Bottleship login: signing out there ends every pass.
CREATE TABLE site_passes (
    token_hash   BLOB PRIMARY KEY NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('ticket', 'pass')),
    site_id      INTEGER NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    session_hash BLOB NOT NULL REFERENCES sessions (token_hash) ON DELETE CASCADE,
    -- Tickets only: where on the site to go once the pass is set.
    return_path  TEXT,
    expires_at   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

CREATE INDEX site_passes_by_session ON site_passes (session_hash);
