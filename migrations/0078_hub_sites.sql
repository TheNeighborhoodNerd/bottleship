-- Hub sites (step 48b): one Bottleship can hold more than one site. This
-- changes nothing on screen. Everything that exists today becomes part of
-- the main site, number 1, and each site-level table learns which site a row
-- belongs to (`hub_site_id`; the name `site_id` already means an uploaded
-- website). Accounts, groups, sign-in, the Server and System pages stay shared
-- by every site.
CREATE TABLE hub_sites (
    id       INTEGER PRIMARY KEY NOT NULL,
    name     TEXT NOT NULL,
    -- Lower case, no port, no trailing dot. The main site's is always the
    -- Caddy domain (empty until one is set).
    domain   TEXT NOT NULL DEFAULT '',
    position INTEGER NOT NULL DEFAULT 0,
    created  INTEGER NOT NULL
) STRICT;
CREATE UNIQUE INDEX hub_sites_one_domain ON hub_sites (domain) WHERE domain != '';

INSERT INTO hub_sites (id, name, domain, position, created)
VALUES (
    1,
    COALESCE((SELECT value FROM settings
              WHERE key = 'site_name' AND trim(value) != '' AND length(value) <= 60),
             'Bottleship'),
    COALESCE((SELECT value FROM settings WHERE key = 'caddy_domain'), ''),
    0,
    CAST(strftime('%s', 'now') AS INTEGER)
);

-- A site's own settings, moved here from `settings`.
CREATE TABLE hub_site_settings (
    hub_site_id INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    key         TEXT NOT NULL,
    value       TEXT NOT NULL,
    updated_at  TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%SZ', 'now')),
    PRIMARY KEY (hub_site_id, key)
) STRICT;
INSERT INTO hub_site_settings (hub_site_id, key, value, updated_at)
SELECT 1, key, value, updated_at FROM settings
WHERE key IN ('site_name', 'site_description', 'not_found_page', 'tagline',
              'custom_css', 'custom_css_version', 'logo_version', 'icon_version',
              'home_visitors', 'home_users', 'home_power_users', 'home_super_users',
              'home_admins', 'home_welcome', 'home_tiles');
DELETE FROM settings
WHERE key IN ('site_name', 'site_description', 'not_found_page', 'tagline',
              'custom_css', 'custom_css_version', 'logo_version', 'icon_version',
              'home_visitors', 'home_users', 'home_power_users', 'home_super_users',
              'home_admins', 'home_welcome', 'home_tiles');

-- Home's choices forget what is deleted (0031), now in the site's settings.
DROP TRIGGER home_choice_page_gone;
DROP TRIGGER home_choice_dashboard_gone;
DROP TRIGGER home_choice_site_gone;
DROP TRIGGER home_choice_app_gone;
CREATE TRIGGER home_choice_dashboard_gone AFTER DELETE ON dashboards
BEGIN
    UPDATE hub_site_settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'dashboard:' || OLD.id;
END;
CREATE TRIGGER home_choice_site_gone AFTER DELETE ON sites
BEGIN
    UPDATE hub_site_settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'site:' || OLD.id;
END;
CREATE TRIGGER home_choice_app_gone AFTER DELETE ON apps
BEGIN
    UPDATE hub_site_settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'app:' || OLD.id;
END;

-- Single-row tables, rebuilt keyed by the site.
CREATE TABLE site_logo_new (
    hub_site_id  INTEGER PRIMARY KEY NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    content_type TEXT NOT NULL
        CHECK (content_type IN ('image/png', 'image/jpeg', 'image/gif', 'image/webp')),
    data         BLOB NOT NULL,
    version      INTEGER NOT NULL
) STRICT;
INSERT INTO site_logo_new SELECT 1, content_type, data, version FROM site_logo;
DROP TABLE site_logo;
ALTER TABLE site_logo_new RENAME TO site_logo;

CREATE TABLE site_icon_new (
    hub_site_id  INTEGER PRIMARY KEY NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    content_type TEXT NOT NULL,
    data         BLOB NOT NULL,
    version      INTEGER NOT NULL
) STRICT;
INSERT INTO site_icon_new SELECT 1, content_type, data, version FROM site_icon;
DROP TABLE site_icon;
ALTER TABLE site_icon_new RENAME TO site_icon;

-- `id` stays: 1 is the live look, 2 the one being previewed.
CREATE TABLE site_looks_new (
    hub_site_id     INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    id              INTEGER NOT NULL CHECK (id IN (1, 2)),
    theme           TEXT NOT NULL,
    accent          TEXT CHECK (accent IS NULL OR (
        length(accent) = 7 AND accent GLOB '#[0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f][0-9a-f]')),
    font            TEXT CHECK (font IS NULL OR font IN ('system', 'atkinson', 'literata', 'nunito', 'own')),
    corners         TEXT CHECK (corners IS NULL OR corners IN ('square', 'small', 'round')),
    background      BLOB,
    background_type TEXT
        CHECK (background_type IS NULL OR background_type IN ('image/png', 'image/jpeg', 'image/webp')),
    version         INTEGER NOT NULL,
    colour_set      TEXT
        CHECK (colour_set IS NULL OR (length(colour_set) BETWEEN 1 AND 24
               AND colour_set NOT GLOB '*[^a-z-]*')),
    PRIMARY KEY (hub_site_id, id)
) STRICT;
INSERT INTO site_looks_new
SELECT 1, id, theme, accent, font, corners, background, background_type, version, colour_set
FROM site_looks;
DROP TABLE site_looks;
ALTER TABLE site_looks_new RENAME TO site_looks;

-- Each site has its own numbered versions of its homepage upload.
CREATE TABLE home_versions_new (
    id          INTEGER PRIMARY KEY,
    hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE,
    number      INTEGER NOT NULL,
    uploaded_at INTEGER NOT NULL,
    uploaded_by TEXT,
    file_name   TEXT NOT NULL,
    file_count  INTEGER NOT NULL,
    total_bytes INTEGER NOT NULL,
    UNIQUE (hub_site_id, number)
) STRICT;
INSERT INTO home_versions_new (id, hub_site_id, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes)
SELECT id, 1, number, uploaded_at, uploaded_by, file_name, file_count, total_bytes FROM home_versions;
DROP TABLE home_versions;
ALTER TABLE home_versions_new RENAME TO home_versions;

CREATE TABLE home_live_new (
    hub_site_id INTEGER PRIMARY KEY NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    version_id  INTEGER REFERENCES home_versions (id) ON DELETE SET NULL
) STRICT;
INSERT INTO home_live_new SELECT 1, version_id FROM home_live;
DROP TABLE home_live;
ALTER TABLE home_live_new RENAME TO home_live;

-- Pages: the web address is unique within a site, not across sites.
-- (Dropping the table drops its triggers, so they are made again.)
CREATE TABLE pages_new (
    id INTEGER PRIMARY KEY,
    hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE,
    title TEXT NOT NULL,
    -- The page's name in its web address (/p/help). Lower case letters,
    -- digits and hyphens only.
    slug TEXT NOT NULL,
    -- Plain text with a few simple marks (see content/body.rs).
    body TEXT NOT NULL,
    -- How it is laid out: 'plain', 'homepage', 'help' or 'faq'.
    layout TEXT NOT NULL DEFAULT 'plain'
        CHECK (layout IN ('plain', 'homepage', 'help', 'faq')),
    -- Order in the list, lowest first.
    position INTEGER NOT NULL,
    -- A draft is seen by admins only, whatever its rule says.
    draft INTEGER NOT NULL DEFAULT 0 CHECK (draft IN (0, 1)),
    -- Who may see it, in the same words as websites and dashboards.
    visibility TEXT NOT NULL DEFAULT 'admins'
        CHECK (visibility IN ('everyone', 'signed_in', 'groups', 'admins')),
    min_rank TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user')),
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    UNIQUE (hub_site_id, slug)
) STRICT;
INSERT INTO pages_new (id, hub_site_id, title, slug, body, layout, position, draft, visibility,
                       min_rank, created_at, updated_at, description)
SELECT id, 1, title, slug, body, layout, position, draft, visibility,
       min_rank, created_at, updated_at, description FROM pages;
DROP TABLE pages;
ALTER TABLE pages_new RENAME TO pages;
CREATE INDEX pages_by_position ON pages (hub_site_id, position, id);
CREATE TRIGGER sidebar_items_page_gone AFTER DELETE ON pages
BEGIN
    DELETE FROM sidebar_items WHERE kind = 'page' AND target = OLD.id;
END;
CREATE TRIGGER home_choice_page_gone AFTER DELETE ON pages
BEGIN
    UPDATE hub_site_settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'page:' || OLD.id;
END;

-- The other site-level tables only gain the column.
ALTER TABLE dashboards     ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;
ALTER TABLE sidebar_items  ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;
ALTER TABLE announcements  ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;
ALTER TABLE redirects      ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;
ALTER TABLE sites          ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;
-- A contact message belongs to the site of the page it came from, and keeps
-- it when that page is deleted.
ALTER TABLE contact_messages ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;
ALTER TABLE apps           ADD COLUMN hub_site_id INTEGER NOT NULL DEFAULT 1 REFERENCES hub_sites (id) ON DELETE CASCADE;

DROP INDEX sidebar_items_target;
CREATE UNIQUE INDEX sidebar_items_target ON sidebar_items (hub_site_id, kind, target)
    WHERE target IS NOT NULL;
DROP INDEX redirects_one_from_per_place;
CREATE UNIQUE INDEX redirects_one_from_per_place
    ON redirects (hub_site_id, COALESCE(site_id, 0), from_path);

-- The main site's domain is always the Caddy domain, and its name the site
-- name: kept in step whichever way they are saved.
CREATE TRIGGER hub_main_domain_set AFTER INSERT ON settings WHEN NEW.key = 'caddy_domain'
BEGIN
    UPDATE hub_sites SET domain = NEW.value WHERE id = 1;
END;
CREATE TRIGGER hub_main_domain_changed AFTER UPDATE ON settings WHEN NEW.key = 'caddy_domain'
BEGIN
    UPDATE hub_sites SET domain = NEW.value WHERE id = 1;
END;
CREATE TRIGGER hub_main_domain_gone AFTER DELETE ON settings WHEN OLD.key = 'caddy_domain'
BEGIN
    UPDATE hub_sites SET domain = '' WHERE id = 1;
END;
-- (An empty or over-long name is shown as "Bottleship", so it is stored so.)
CREATE TRIGGER hub_main_name_set AFTER INSERT ON hub_site_settings
WHEN NEW.hub_site_id = 1 AND NEW.key = 'site_name'
BEGIN
    UPDATE hub_sites
       SET name = CASE WHEN trim(NEW.value) = '' OR length(NEW.value) > 60
                       THEN 'Bottleship' ELSE NEW.value END
     WHERE id = 1;
END;
CREATE TRIGGER hub_main_name_changed AFTER UPDATE ON hub_site_settings
WHEN NEW.hub_site_id = 1 AND NEW.key = 'site_name'
BEGIN
    UPDATE hub_sites
       SET name = CASE WHEN trim(NEW.value) = '' OR length(NEW.value) > 60
                       THEN 'Bottleship' ELSE NEW.value END
     WHERE id = 1;
END;
CREATE TRIGGER hub_main_name_gone AFTER DELETE ON hub_site_settings
WHEN OLD.hub_site_id = 1 AND OLD.key = 'site_name'
BEGIN
    UPDATE hub_sites SET name = 'Bottleship' WHERE id = 1;
END;
