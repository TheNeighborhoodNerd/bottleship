-- Website files on disk (2026-11-13: drop the upload size limits;
-- 2026-11-14: files on disk, option B). New files are kept in the data
-- folder under `site-files/`, named by their fingerprint, so a file is never
-- held whole in memory and big videos can be read in parts. `data` stays
-- for files uploaded before this change (served from here as before) and is
-- empty (NULL) for files on disk. `size` is the file's length either way.
--
-- SQLite can't drop a NOT NULL, so the table is rebuilt (foreign keys are
-- off around migrations, see db.rs, and every link is checked before the
-- change is saved).

CREATE TABLE site_blobs_new (
    hash BLOB PRIMARY KEY NOT NULL,
    size INTEGER NOT NULL CHECK (size >= 0),
    data BLOB
) STRICT;

INSERT INTO site_blobs_new (hash, size, data)
    SELECT hash, length(data), data FROM site_blobs;

DROP TABLE site_blobs;
ALTER TABLE site_blobs_new RENAME TO site_blobs;
