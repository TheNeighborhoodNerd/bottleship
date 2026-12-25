-- App widgets (roadmap step 13, f82): dashboard tiles with live news from
-- apps on the home network (what's playing on Jellyfin, Pi-hole's counts,
-- upcoming releases from Sonarr and Radarr).
--
-- A new tile kind, 'widget'. SQLite can't change a CHECK, so the tiles
-- table is rebuilt the way SQLite's documentation describes (foreign keys
-- are switched off around migrations by db.rs, and checked afterwards).

CREATE TABLE tiles_new (
    id INTEGER PRIMARY KEY,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    position INTEGER NOT NULL DEFAULT 0,
    kind TEXT NOT NULL CHECK (kind IN ('app', 'link', 'note', 'clock', 'widget')),
    title TEXT NOT NULL,
    -- For apps and links: an http:// or https:// address. For widgets: the
    -- app's own address people open (optional).
    address TEXT NOT NULL DEFAULT '',
    body TEXT NOT NULL DEFAULT '',
    width INTEGER NOT NULL DEFAULT 1 CHECK (width BETWEEN 1 AND 4),
    height INTEGER NOT NULL DEFAULT 1 CHECK (height BETWEEN 1 AND 3),
    visibility TEXT NOT NULL DEFAULT 'same'
        CHECK (visibility IN ('same', 'signed_in', 'groups', 'admins')),
    min_rank TEXT NOT NULL DEFAULT 'user'
        CHECK (min_rank IN ('user', 'power_user', 'super_user')),
    up INTEGER CHECK (up IN (0, 1)),
    checked_at INTEGER
) STRICT;

INSERT INTO tiles_new (id, dashboard_id, position, kind, title, address, body, width, height,
                       visibility, min_rank, up, checked_at)
    SELECT id, dashboard_id, position, kind, title, address, body, width, height,
           visibility, min_rank, up, checked_at
    FROM tiles;

DROP TABLE tiles;
ALTER TABLE tiles_new RENAME TO tiles;
CREATE INDEX tiles_by_dashboard ON tiles (dashboard_id, position);

-- What a widget tile reads, and what it last found. Never shown to
-- visitors: they see only the tile, drawn from `result`.
CREATE TABLE widgets (
    tile_id INTEGER PRIMARY KEY NOT NULL REFERENCES tiles (id) ON DELETE CASCADE,
    -- Which app: how Bottleship asks it, and what the tile shows.
    service TEXT NOT NULL CHECK (service IN ('jellyfin', 'pihole', 'sonarr', 'radarr')),
    -- Where Bottleship asks, from the server: http://host:port, maybe with a
    -- path. Usually a home-network address, not the one people open.
    fetch_from TEXT NOT NULL,
    -- The app's API key (or Pi-hole's password), sealed with Bottleship's key
    -- file and tied to this tile, like two-factor secrets. NULL: none given.
    secret BLOB,
    -- Bottleship's own JSON of what to show (see src/widgets), NULL until the
    -- first answer.
    result TEXT,
    fetched_at INTEGER,
    -- Words for the admin when the last try failed, NULL when it worked.
    problem TEXT
) STRICT;
