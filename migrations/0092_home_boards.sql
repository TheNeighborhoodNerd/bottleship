-- Step s64 (64d): a home board for a person and for a group, besides the
-- Homepage settings' choice for each rank. Each site (step 48) has its own.
-- A board's, person's or group's end takes its rows with it.
CREATE TABLE account_home_boards (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    hub_site_id INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    PRIMARY KEY (account_id, hub_site_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX account_home_boards_by_dashboard ON account_home_boards (dashboard_id);

CREATE TABLE group_home_boards (
    group_id INTEGER NOT NULL REFERENCES groups (id) ON DELETE CASCADE,
    hub_site_id INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    -- Which group's counts for someone in several: the lowest.
    position INTEGER NOT NULL CHECK (position BETWEEN 1 AND 999),
    PRIMARY KEY (group_id, hub_site_id)
) STRICT, WITHOUT ROWID;
CREATE INDEX group_home_boards_by_dashboard ON group_home_boards (dashboard_id);
