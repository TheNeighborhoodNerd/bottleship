-- #585: the numbers of a connected app that a graph item shows, one a
-- minute for 24 hours. With the app and address they were read from, so a
-- connection pointed elsewhere starts again.
CREATE TABLE graph_numbers (
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    at            INTEGER NOT NULL,
    kind          TEXT NOT NULL,
    address       TEXT NOT NULL,
    value         REAL NOT NULL,
    PRIMARY KEY (connection_id, name, at)
) STRICT, WITHOUT ROWID;
CREATE INDEX graph_numbers_by_time ON graph_numbers (at);
