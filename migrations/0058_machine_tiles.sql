-- Step 45e (f133): the server-health tile. A tile of the new kind 'machine'
-- shows a paired Ghostship machine's latest readings and its warnings.
--
-- SQLite can't change a CHECK, so the tiles table is rebuilt the way
-- SQLite's documentation describes (as in 0012; foreign keys are switched
-- off around migrations by db.rs, and checked afterwards).

CREATE TABLE tiles_new (
    id INTEGER PRIMARY KEY,
    dashboard_id INTEGER NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    position INTEGER NOT NULL DEFAULT 0,
    kind TEXT NOT NULL CHECK (kind IN ('app', 'link', 'note', 'clock', 'widget', 'machine')),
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
    checked_at INTEGER,
    icon TEXT CHECK (icon IS NULL OR length(icon) <= 80),
    -- For machine tiles: which machine. NULL once that machine is removed
    -- (the tile then says so, and shows nothing of it).
    machine_id TEXT REFERENCES machines (id) ON DELETE SET NULL
) STRICT;

INSERT INTO tiles_new (id, dashboard_id, position, kind, title, address, body, width, height,
                       visibility, min_rank, up, checked_at, icon)
    SELECT id, dashboard_id, position, kind, title, address, body, width, height,
           visibility, min_rank, up, checked_at, icon
    FROM tiles;

DROP TABLE tiles;
ALTER TABLE tiles_new RENAME TO tiles;
CREATE INDEX tiles_by_dashboard ON tiles (dashboard_id, position);
CREATE INDEX tiles_by_machine ON tiles (machine_id) WHERE machine_id IS NOT NULL;

-- Who added (and so paired) each machine, for the rank rule: a Co-Admin
-- can't show the Admin's machine to members. NULL for machines added before
-- this step, or once that account is gone: then it counts as the Admin's,
-- the narrowest reading.
ALTER TABLE machines ADD COLUMN made_by INTEGER REFERENCES accounts (id) ON DELETE SET NULL;
