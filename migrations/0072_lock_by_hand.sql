-- Step 45 (Stalwart mailboxes, f132): an app account that Bottleship can't
-- lock itself is kept as a to-do for an admin ('lock_by_hand') after its
-- member is removed, until an admin presses Done. SQLite can't change a
-- CHECK, so the table is made again. Renumber if another migration lands
-- first.
CREATE TABLE app_accounts_new (
    id            INTEGER PRIMARY KEY,
    account_id    INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    username      TEXT NOT NULL,
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    app_id        TEXT NOT NULL,
    made_at       INTEGER NOT NULL,
    state         TEXT NOT NULL DEFAULT 'made'
                      CHECK (state IN ('made', 'remove_failed', 'lock_by_hand')),
    problem       TEXT,
    app_login     TEXT
) STRICT;
INSERT INTO app_accounts_new
    (id, account_id, username, connection_id, app_id, made_at, state, problem, app_login)
    SELECT id, account_id, username, connection_id, app_id, made_at, state, problem, app_login
    FROM app_accounts;
DROP TABLE app_accounts;
ALTER TABLE app_accounts_new RENAME TO app_accounts;
