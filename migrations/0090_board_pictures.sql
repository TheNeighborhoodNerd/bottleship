-- Step s64 (64d): a board's background picture. Its attachment, repeat and
-- size are the board's own columns (0086).
CREATE TABLE board_pictures (
    dashboard_id INTEGER PRIMARY KEY NOT NULL REFERENCES dashboards (id) ON DELETE CASCADE,
    content_type TEXT NOT NULL CHECK (content_type IN ('image/png', 'image/jpeg', 'image/webp')),
    data BLOB NOT NULL CHECK (length(data) <= 8388608),
    -- In the picture's address, so a new picture has a new address.
    version INTEGER NOT NULL
) STRICT;
