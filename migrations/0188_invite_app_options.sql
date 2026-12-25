-- What an invite chose for the account it makes in an app (Stage 5, Invites):
-- downloads, live TV, devices at once, which libraries. `value` is 1 or 0
-- for a yes/no, a number, or for `libraries` the chosen ids joined by commas.
-- Only values the app's integration file names are ever sent to the app.
CREATE TABLE invite_app_options (
    invite_id     INTEGER NOT NULL REFERENCES invites (id) ON DELETE CASCADE,
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    key           TEXT NOT NULL,
    value         TEXT NOT NULL,
    PRIMARY KEY (invite_id, connection_id, key)
) STRICT, WITHOUT ROWID;
