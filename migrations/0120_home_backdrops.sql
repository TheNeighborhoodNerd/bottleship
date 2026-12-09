-- Home backdrops (#461, 2026-12-03): the Sign in template shows artwork
-- from the Jellyfin and Plex libraries the admin ticked on Settings ->
-- Homepage (none at first). Bottleship fetches a few pictures through the
-- app connection once a day and serves them itself, so a visitor's browser
-- never contacts Jellyfin or Plex.

-- The ticked libraries. A removed connection takes its libraries with it.
CREATE TABLE home_backdrop_sources (
    hub_site_id   INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    connection_id INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    -- The library's id in Jellyfin, or its section number in Plex.
    library       TEXT NOT NULL CHECK (length(library) BETWEEN 1 AND 100),
    -- Its name when it was ticked, for the Homepage screen.
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 200),
    PRIMARY KEY (hub_site_id, connection_id, library)
) STRICT, WITHOUT ROWID;

-- The pictures served at /home-backdrops/1 to /home-backdrops/6: JPEG, PNG
-- or WebP, checked, at most 1.5 MB each.
CREATE TABLE home_backdrops (
    hub_site_id INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    slot        INTEGER NOT NULL CHECK (slot BETWEEN 1 AND 6),
    kind        TEXT NOT NULL CHECK (kind IN ('image/jpeg', 'image/png', 'image/webp')),
    bytes       BLOB NOT NULL CHECK (length(bytes) BETWEEN 1 AND 1500000),
    fetched_at  INTEGER NOT NULL,
    PRIMARY KEY (hub_site_id, slot)
) STRICT, WITHOUT ROWID;
