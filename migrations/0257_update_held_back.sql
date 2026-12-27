-- A container whose update was put back: the update window leaves that newer
-- image alone, so the app isn't stopped for it again each time the window
-- opens. A person pressing Update still tries.
CREATE TABLE update_held_back (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    container TEXT NOT NULL CHECK (length(container) BETWEEN 1 AND 128),
    -- Which newer image: the start of its digest.
    version TEXT NOT NULL,
    PRIMARY KEY (machine_id, container)
) STRICT;
-- The start of the newer image's digest, to tell one newer image from the
-- next: the version label is often missing, or the same.
ALTER TABLE container_updates ADD COLUMN digest TEXT;
