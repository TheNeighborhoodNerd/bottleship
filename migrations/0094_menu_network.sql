-- 2026-11-25: Network is one of the menu's main pages for those who want it.
-- Each person may leave it out of their own menu; it shows until they do.
ALTER TABLE accounts ADD COLUMN menu_hide_network INTEGER NOT NULL DEFAULT 0
    CHECK (menu_hide_network IN (0, 1));
