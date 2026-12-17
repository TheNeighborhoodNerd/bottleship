-- Groups and tags for status checks (#521, task 5). A check belongs to one
-- group at most and has any number of tags. They are kept by the check's
-- address, like its history and alerts, so renaming nothing loses them.
-- Deleting a group or a tag lets go of its checks and never removes one.
CREATE TABLE check_groups (
    id       INTEGER PRIMARY KEY,
    name     TEXT NOT NULL UNIQUE COLLATE NOCASE,
    position INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE check_tags (
    id    INTEGER PRIMARY KEY,
    name  TEXT NOT NULL UNIQUE COLLATE NOCASE,
    color TEXT NOT NULL
);
CREATE TABLE check_group_members (
    address  TEXT PRIMARY KEY,
    group_id INTEGER NOT NULL REFERENCES check_groups (id) ON DELETE CASCADE
);
CREATE TABLE check_tag_members (
    address TEXT NOT NULL,
    tag_id  INTEGER NOT NULL REFERENCES check_tags (id) ON DELETE CASCADE,
    PRIMARY KEY (address, tag_id)
);
