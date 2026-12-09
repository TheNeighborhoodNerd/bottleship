-- Home (the homepage plan, 2026-11-17): what `/` shows each kind of person,
-- and the admin's own uploaded Home.

-- ----- Home (the homepage plan, 2026-11-17) -----------------------------------

-- `/` shows what Settings -> Homepage says for each kind of person. The
-- choices are words: signin, builtin, custom, page:<id>, dashboard:<id>,
-- app:<id> and site:<id>. The old per-rank landing dashboards move across
-- (a dashboard stays, anything else becomes Bottleship Home) and the
-- `landing_*` rows go.
INSERT OR IGNORE INTO settings (key, value)
    SELECT 'home_' || substr(key, 9),
           CASE WHEN value LIKE 'dashboard:%' THEN value ELSE 'builtin' END
    FROM settings
    WHERE key IN ('landing_admins', 'landing_super_users', 'landing_power_users', 'landing_users');
DELETE FROM settings
    WHERE key IN ('landing_admins', 'landing_super_users', 'landing_power_users', 'landing_users');
INSERT OR IGNORE INTO settings (key, value) VALUES
    ('home_visitors', 'signin'),
    ('home_users', 'builtin'),
    ('home_power_users', 'builtin'),
    ('home_super_users', 'builtin'),
    ('home_admins', 'builtin'),
    -- The admin's welcome message on Bottleship Home (plain text).
    ('home_welcome', ''),
    -- Which groups of tiles Bottleship Home shows.
    ('home_tiles', 'apps,sites,pages,dashboards');

-- The admin's own Home: a page (or a zip) uploaded on the Homepage screen,
-- kept as numbered versions like a hosted website. The file contents are in
-- the same store as websites' (`site_blobs`), so backups carry them.
CREATE TABLE home_versions (
    id          INTEGER PRIMARY KEY,
    number      INTEGER NOT NULL UNIQUE,
    uploaded_at INTEGER NOT NULL,
    uploaded_by TEXT,
    file_name   TEXT NOT NULL,
    file_count  INTEGER NOT NULL,
    total_bytes INTEGER NOT NULL
) STRICT;

CREATE TABLE home_files (
    version_id INTEGER NOT NULL REFERENCES home_versions (id) ON DELETE CASCADE,
    -- The path inside the upload, without a leading "/": "css/home.css".
    path       TEXT NOT NULL,
    hash       BLOB NOT NULL REFERENCES site_blobs (hash),
    PRIMARY KEY (version_id, path)
) STRICT, WITHOUT ROWID;

CREATE INDEX home_files_by_hash ON home_files (hash);

-- The version people see. One row; NULL until something is uploaded.
CREATE TABLE home_live (
    id         INTEGER PRIMARY KEY CHECK (id = 1),
    version_id INTEGER REFERENCES home_versions (id) ON DELETE SET NULL
) STRICT;
INSERT INTO home_live (id, version_id) VALUES (1, NULL);
