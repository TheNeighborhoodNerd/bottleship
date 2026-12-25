-- Each person's own menu, the same in every theme (#324; 2026-11-26).
-- One row an item, for people who changed their menu; someone with no rows
-- has the defaults, worked out in Rust (src/sidebar/personal.rs). The items
-- are a fixed list there, never free text.
CREATE TABLE account_menu (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    item       TEXT NOT NULL CHECK (item IN ('home', 'dashboards', 'status', 'network', 'machines')),
    shown      INTEGER NOT NULL CHECK (shown IN (0, 1)),
    position   INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (account_id, item)
) STRICT;

-- Whoever left Network out of their menu (0094) keeps it out; the rest of
-- their menu is their role's defaults, in order (a member: Home and Status).
-- menu_hide_network stays in accounts, no longer read (a column can't be
-- dropped while its CHECK names it).
INSERT INTO account_menu (account_id, item, shown, position)
SELECT accounts.id, defaults.item,
       CASE WHEN accounts.role = 'admin' THEN defaults.item <> 'network'
            ELSE defaults.item IN ('home', 'status') END,
       defaults.position
FROM accounts
JOIN (SELECT 'home' AS item, 0 AS position
      UNION ALL SELECT 'dashboards', 1
      UNION ALL SELECT 'status', 2
      UNION ALL SELECT 'network', 3
      UNION ALL SELECT 'machines', 4) AS defaults
WHERE accounts.menu_hide_network = 1;
