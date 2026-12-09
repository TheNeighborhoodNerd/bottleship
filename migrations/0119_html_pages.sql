-- Every page can be HTML (#464, 2026-12-03). A page keeps its text; when
-- `html` is 1 it shows its uploaded or pasted HTML instead, always
-- sandboxed. The HTML is kept like a subdomain's upload: numbered versions,
-- the newest few kept, going back is one button, and the file contents share
-- the subdomains' store (`site_blobs`), so backups carry them.
ALTER TABLE pages ADD COLUMN html INTEGER NOT NULL DEFAULT 0 CHECK (html IN (0, 1));
-- 1: inside the site's menu and theme (the HTML in a sandboxed frame);
-- 0: full screen, the HTML alone.
ALTER TABLE pages ADD COLUMN framed INTEGER NOT NULL DEFAULT 1 CHECK (framed IN (0, 1));

CREATE TABLE page_versions (
    id          INTEGER PRIMARY KEY,
    page_id     INTEGER NOT NULL REFERENCES pages (id) ON DELETE CASCADE,
    number      INTEGER NOT NULL,
    uploaded_at INTEGER NOT NULL,
    uploaded_by TEXT,
    file_name   TEXT NOT NULL,
    file_count  INTEGER NOT NULL,
    total_bytes INTEGER NOT NULL,
    -- 32 random hex digits: the version's files are served under
    -- /p-files/<secret>/. A sandboxed page's own requests carry no cookies,
    -- so its files can't be checked against who is looking; only a page
    -- that passed the access check hands this name out.
    secret      TEXT NOT NULL UNIQUE CHECK (length(secret) = 32),
    UNIQUE (page_id, number)
) STRICT;

CREATE TABLE page_files (
    version_id INTEGER NOT NULL REFERENCES page_versions (id) ON DELETE CASCADE,
    -- The path inside the upload, without a leading "/": "css/page.css".
    path       TEXT NOT NULL,
    hash       BLOB NOT NULL REFERENCES site_blobs (hash),
    PRIMARY KEY (version_id, path)
) STRICT, WITHOUT ROWID;

CREATE INDEX page_files_by_hash ON page_files (hash);

-- The version people see; none until something is uploaded.
CREATE TABLE page_live (
    page_id    INTEGER PRIMARY KEY REFERENCES pages (id) ON DELETE CASCADE,
    version_id INTEGER REFERENCES page_versions (id) ON DELETE SET NULL
) STRICT;

-- Outside sites an admin allowed (#464, 2026-12-03: "allowed per domain,
-- never all of https:"), for one page or one subdomain. Everything else from
-- other sites is blocked by the browser.
CREATE TABLE outside_allowed (
    id         INTEGER PRIMARY KEY,
    page_id    INTEGER REFERENCES pages (id) ON DELETE CASCADE,
    site_id    INTEGER REFERENCES sites (id) ON DELETE CASCADE,
    -- A site's name only, lower case: "cdn.example.net".
    host       TEXT NOT NULL CHECK (length(host) BETWEEN 1 AND 253),
    allowed_at INTEGER NOT NULL,
    -- Who allowed it; NULL when Bottleship did, at the upgrade below.
    allowed_by TEXT,
    CHECK ((page_id IS NOT NULL) + (site_id IS NOT NULL) = 1)
) STRICT;
CREATE UNIQUE INDEX outside_allowed_page ON outside_allowed (page_id, host)
    WHERE page_id IS NOT NULL;
CREATE UNIQUE INDEX outside_allowed_site ON outside_allowed (site_id, host)
    WHERE site_id IS NOT NULL;

-- Until this upgrade, subdomains and the own Home could load anything from
-- an https: address. When Bottleship next starts, it first moves each
-- site's own Home over as an ordinary page (`crate::sites::home`), then
-- allows each subdomain and page the sites its live upload already uses (so
-- nothing breaks unexplained), tells the admins, and sets this.
CREATE TABLE outside_upgrade (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    done_at INTEGER
) STRICT;
INSERT INTO outside_upgrade (id, done_at) VALUES (1, NULL);
