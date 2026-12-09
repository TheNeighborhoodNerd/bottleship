-- Step s64 (64f): an app connection can be asked for more than its tile's
-- lines: what it is downloading, what is missing, what is new. Each is read
-- on its own; '' is the tile's lines. Answers are only kept between reads, so
-- the old ones go.
DROP TABLE connection_reads;
CREATE TABLE connection_reads (
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    view TEXT NOT NULL DEFAULT '' CHECK (length(view) <= 20),
    kind TEXT NOT NULL,
    address TEXT NOT NULL,
    result TEXT,
    fetched_at INTEGER NOT NULL,
    problem TEXT,
    PRIMARY KEY (connection_id, view)
) STRICT;
