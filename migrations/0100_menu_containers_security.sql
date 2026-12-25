-- Migration 100. Containers and Security join the items a person's menu can
-- hold (#323). The CHECK on item names every allowed word, so the table is
-- rebuilt (copy, drop, rename); the saved rows keep their order and choices.
CREATE TABLE account_menu_new (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    item       TEXT NOT NULL CHECK (item IN ('home', 'dashboards', 'status', 'network', 'machines', 'containers', 'security')),
    shown      INTEGER NOT NULL CHECK (shown IN (0, 1)),
    position   INTEGER NOT NULL CHECK (position >= 0),
    PRIMARY KEY (account_id, item)
) STRICT;
INSERT INTO account_menu_new (account_id, item, shown, position)
    SELECT account_id, item, shown, position FROM account_menu;
DROP TABLE account_menu;
ALTER TABLE account_menu_new RENAME TO account_menu;
