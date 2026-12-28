-- Groups inside groups (the Status board). A group may sit inside another,
-- and a name only has to be new among the groups beside it, so two "Cellar"
-- groups under different parents stay two. The order within a parent is
-- `position`. Every group and its checks are carried over as they are.
-- The table is built again because the old one kept names unique over all
-- of them; links are not checked while a migration rebuilds a table.
CREATE TABLE check_groups_new (
    id        INTEGER PRIMARY KEY,
    name      TEXT NOT NULL COLLATE NOCASE,
    position  INTEGER NOT NULL DEFAULT 0,
    parent_id INTEGER REFERENCES check_groups (id) ON DELETE SET NULL
);
INSERT INTO check_groups_new (id, name, position)
    SELECT id, name, position FROM check_groups;
DROP TABLE check_groups;
ALTER TABLE check_groups_new RENAME TO check_groups;
CREATE UNIQUE INDEX check_groups_by_name ON check_groups (IFNULL(parent_id, 0), name);
