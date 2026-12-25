-- What a new invite starts with for an app (Invites): the choices an admin
-- saved as the defaults for that app (downloads, live TV, devices at once,
-- libraries). Same keys and values as `invite_app_options`; only values that
-- differ from the app's own default are kept. Additive.
CREATE TABLE connection_invite_defaults (
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    key           TEXT NOT NULL,
    value         TEXT NOT NULL,
    PRIMARY KEY (connection_id, key)
) STRICT, WITHOUT ROWID;
