-- Checks an admin deleted although something still points at their address (a
-- dashboard app, a website, a connection). The round leaves these addresses
-- alone and no list shows them.
CREATE TABLE removed_checks (
    address    TEXT PRIMARY KEY NOT NULL,
    name       TEXT NOT NULL,
    removed_at INTEGER NOT NULL
) STRICT;

-- A check whose app was deleted: its history waits its 30 days, out of the
-- lists, and shows again if something comes to point at its address.
ALTER TABLE monitors ADD COLUMN put_away INTEGER NOT NULL DEFAULT 0;

-- When an app lost its last dashboard tile: it isn't watched then, unless
-- something else shows it. NULL: it has a tile, or never had one (an import).
-- Triggers, so that every way a tile can go or come is covered; a migration
-- that rebuilds `tiles` must make them again.
ALTER TABLE board_apps ADD COLUMN off_boards_since INTEGER;

CREATE TRIGGER board_app_off_boards AFTER DELETE ON tiles
WHEN OLD.board_app_id IS NOT NULL
 AND NOT EXISTS (SELECT 1 FROM tiles WHERE board_app_id = OLD.board_app_id)
BEGIN
    UPDATE board_apps SET off_boards_since = CAST(strftime('%s', 'now') AS INTEGER)
     WHERE id = OLD.board_app_id;
END;

CREATE TRIGGER board_app_on_a_new_tile AFTER INSERT ON tiles
WHEN NEW.board_app_id IS NOT NULL
BEGIN
    UPDATE board_apps SET off_boards_since = NULL WHERE id = NEW.board_app_id;
END;

CREATE TRIGGER board_app_on_a_tile AFTER UPDATE OF board_app_id ON tiles
WHEN NEW.board_app_id IS NOT NULL
BEGIN
    UPDATE board_apps SET off_boards_since = NULL WHERE id = NEW.board_app_id;
END;

-- A tile pointed at another app: the one it left may have none now.
CREATE TRIGGER board_app_off_its_tile AFTER UPDATE OF board_app_id ON tiles
WHEN OLD.board_app_id IS NOT NULL
 AND OLD.board_app_id IS NOT NEW.board_app_id
 AND NOT EXISTS (SELECT 1 FROM tiles WHERE board_app_id = OLD.board_app_id)
BEGIN
    UPDATE board_apps SET off_boards_since = CAST(strftime('%s', 'now') AS INTEGER)
     WHERE id = OLD.board_app_id;
END;
