-- Containers C2: the newest update report from each machine's Ghostship,
-- one row per container, replaced whole by each report, removed with the
-- machine.
CREATE TABLE container_updates (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    container TEXT NOT NULL CHECK (length(container) <= 128),
    image TEXT NOT NULL CHECK (length(image) <= 300),
    state TEXT NOT NULL CHECK (state IN ('newer', 'current', 'unknown', 'pinned')),
    source TEXT NOT NULL CHECK (source IN ('registry', 'podman')),
    can_update INTEGER NOT NULL CHECK (can_update IN (0, 1)),
    why_not TEXT CHECK (why_not IS NULL OR length(why_not) <= 300),
    quadlet INTEGER NOT NULL CHECK (quadlet IN (0, 1)),
    volumes TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(volumes) AND length(volumes) <= 1000),
    checked_at INTEGER NOT NULL,
    PRIMARY KEY (machine_id, container)
) STRICT;
