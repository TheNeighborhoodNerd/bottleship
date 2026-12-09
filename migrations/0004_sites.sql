-- Hosted sites (f24), their uploaded versions (f27), and the files in them.
-- All times are whole seconds since 1970 (UTC).
--
-- Files live in the database, not as loose files in the data folder: a name
-- from a zip is only ever a key in a table, so no name can reach somewhere
-- on the disk it shouldn't, and backing up Bottleship still means backing up the
-- data folder.

-- One row per site. Each site has its own address (a subdomain such as
-- blog.example.com), never a folder under Bottleship's own address.
CREATE TABLE sites (
    id           INTEGER PRIMARY KEY NOT NULL,
    -- Lower case, no port, no trailing dot.
    address      TEXT NOT NULL UNIQUE,
    -- The version visitors see. Always set once the site's first upload is
    -- stored (both happen in one transaction).
    live_version INTEGER,
    created_at   INTEGER NOT NULL
) STRICT;

-- Each upload of a site. The newest few are kept so a broken upload can be
-- undone in one click.
CREATE TABLE site_versions (
    id          INTEGER PRIMARY KEY NOT NULL,
    site_id     INTEGER NOT NULL REFERENCES sites (id) ON DELETE CASCADE,
    -- 1 for a site's first upload, then 2, 3... Shown to the admin.
    number      INTEGER NOT NULL,
    uploaded_at INTEGER NOT NULL,
    -- The uploader's name at the time (like the activity log, it outlives
    -- the account).
    uploaded_by TEXT,
    -- The name of the uploaded file, for the admin to recognise it.
    file_name   TEXT NOT NULL,
    file_count  INTEGER NOT NULL,
    total_bytes INTEGER NOT NULL,
    UNIQUE (site_id, number)
) STRICT;

-- File contents, stored once however many versions share them, named by
-- their SHA-256.
CREATE TABLE site_blobs (
    hash BLOB PRIMARY KEY NOT NULL,
    data BLOB NOT NULL
) STRICT;

CREATE TABLE site_files (
    version_id INTEGER NOT NULL REFERENCES site_versions (id) ON DELETE CASCADE,
    -- The path inside the site, without a leading "/": "css/site.css".
    path       TEXT NOT NULL,
    hash       BLOB NOT NULL REFERENCES site_blobs (hash),
    PRIMARY KEY (version_id, path)
) STRICT, WITHOUT ROWID;

CREATE INDEX site_files_by_hash ON site_files (hash);
