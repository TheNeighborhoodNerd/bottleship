-- Several tags on a network device: an admin's own words for it, with a
-- theme colour, like the tags of status checks. Only admins see them. A tag
-- no device has any more is removed.
CREATE TABLE network_tags (
    id    INTEGER PRIMARY KEY,
    name  TEXT NOT NULL UNIQUE COLLATE NOCASE CHECK (length(name) BETWEEN 1 AND 40),
    color TEXT NOT NULL
) STRICT;
CREATE TABLE network_tag_members (
    mac    TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    tag_id INTEGER NOT NULL REFERENCES network_tags (id) ON DELETE CASCADE,
    PRIMARY KEY (mac, tag_id)
) STRICT;
CREATE INDEX network_tag_members_tag ON network_tag_members (tag_id);
