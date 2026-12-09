-- Step s64 (64e): board items that read app connections (weather, news
-- feeds, calendar). Each connection is read once, however many items show
-- it; which ones an item shows is in its options.
CREATE TABLE connection_reads (
    connection_id INTEGER PRIMARY KEY NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    -- What was asked, and where: an answer is shown only while the connection
    -- is still that app at that address.
    kind TEXT NOT NULL,
    address TEXT NOT NULL,
    -- Bottleship's own JSON of what to show (src/widgets), NULL until the
    -- first answer.
    result TEXT,
    fetched_at INTEGER NOT NULL,
    -- Words for the admin when the last try failed, NULL when it worked.
    problem TEXT
) STRICT;
