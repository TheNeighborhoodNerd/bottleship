-- Containers C3: each machine's stacks as its Ghostship last listed them
-- (names, units, hashes and warnings, never any file's text), and where
-- each stack Bottleship wrote came from.
CREATE TABLE machine_stacks (
    machine_id TEXT PRIMARY KEY REFERENCES machines (id) ON DELETE CASCADE,
    at INTEGER NOT NULL,
    engine TEXT NOT NULL CHECK (engine IN ('podman', 'docker', 'unknown')),
    selinux INTEGER CHECK (selinux IS NULL OR selinux IN (0, 1)),
    -- JSON of the stack summaries.
    report TEXT NOT NULL,
    truncated INTEGER NOT NULL CHECK (truncated IN (0, 1))
) STRICT;

CREATE TABLE stack_notes (
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind TEXT NOT NULL CHECK (kind IN ('quadlet', 'compose')),
    role TEXT NOT NULL CHECK (role IN ('quadlets', 'stacks', 'compose', 'compose_stacks')),
    folder INTEGER NOT NULL CHECK (folder BETWEEN 0 AND 255),
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    source TEXT NOT NULL CHECK (source IN ('hand', 'template', 'git', 'convert')),
    template_key TEXT CHECK (template_key IS NULL OR length(template_key) <= 64),
    made_by INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    made_at INTEGER NOT NULL,
    last_action_at INTEGER,
    last_result TEXT CHECK (last_result IS NULL OR length(last_result) <= 300),
    PRIMARY KEY (machine_id, kind, role, folder, name)
) STRICT;
