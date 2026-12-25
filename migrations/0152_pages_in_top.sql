-- Pages and subdomains in the top bar (0.0.4, plan 2026-12-13-top-bar-pages-subdomains).
-- Each person chooses; on unless they turn it off.
ALTER TABLE accounts ADD COLUMN pages_in_top INTEGER NOT NULL DEFAULT 1
    CHECK (pages_in_top IN (0, 1));
