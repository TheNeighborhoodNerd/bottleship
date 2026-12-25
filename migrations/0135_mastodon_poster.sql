-- Where announcements can also be posted on Mastodon (#525): one server and
-- one key that can only post. The key is sealed; `shown` is the address.
CREATE TABLE mastodon_poster (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    shown   TEXT NOT NULL,
    sealed  BLOB NOT NULL,
    made_at INTEGER NOT NULL
) STRICT;
