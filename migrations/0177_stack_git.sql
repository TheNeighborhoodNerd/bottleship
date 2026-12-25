-- Containers C4 (spec section 11): a stack Bottleship wrote may be
-- redeployed from a Git repository. Only hashes of versions are kept, never
-- a file's text (as for stacks everywhere).
CREATE TABLE stack_git (
    id             INTEGER PRIMARY KEY NOT NULL,
    machine_id     TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind           TEXT NOT NULL CHECK (kind IN ('quadlet', 'compose')),
    role           TEXT NOT NULL CHECK (role IN ('stacks', 'compose_stacks')),
    folder         INTEGER NOT NULL CHECK (folder BETWEEN 0 AND 255),
    name           TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    host_kind      TEXT NOT NULL CHECK (host_kind IN ('forgejo', 'github')),
    repository     TEXT NOT NULL CHECK (length(repository) <= 300),
    branch         TEXT NOT NULL CHECK (length(branch) BETWEEN 1 AND 200),
    -- The folder in the repository ('' for its top).
    path           TEXT NOT NULL CHECK (length(path) <= 200),
    hook_secret    BLOB NOT NULL,
    read_token     BLOB,
    -- NULL: only when the Git host's webhook says.
    every_minutes  INTEGER CHECK (every_minutes IS NULL OR every_minutes IN (5, 15, 60, 360, 1440)),
    -- SHA-256 over the sorted names and texts of the version an admin
    -- approved (or that deployed on its own after it), and what it was
    -- allowed to do (JSON list of the review's power lines): a later
    -- version asking for more waits for an admin.
    approved_hash  BLOB,
    approved_powers TEXT NOT NULL DEFAULT '[]' CHECK (length(approved_powers) <= 20000),
    held_hash      BLOB,
    held_reason    TEXT CHECK (held_reason IS NULL OR length(held_reason) <= 300),
    last_at        INTEGER,
    last_result    TEXT CHECK (last_result IS NULL OR length(last_result) <= 300),
    set_by         INTEGER REFERENCES accounts (id) ON DELETE SET NULL,
    UNIQUE (machine_id, kind, role, folder, name)
) STRICT;

-- Two new kinds of event: a stack's new version from Git didn't start and
-- was put back, and one waits for an admin.
CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action',
                'update_put_back', 'update_broken',
                'machine_warning', 'machine_cleared', 'bottleship_down',
                'cloudflare_problem', 'cloudflare_address', 'device_new',
                'number_alert', 'number_cleared', 'heartbeat_late', 'heartbeat_back',
                'intrusion_alert', 'suricata_stopped', 'suricata_back',
                'device_changed', 'device_port_new', 'device_gone',
                'member_expired', 'app_still_down', 'report_new',
                'container_alert', 'stack_put_back', 'stack_waiting')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL,
    address TEXT
) STRICT;
INSERT INTO event_outbox_new (id, kind, subject, at, address)
    SELECT id, kind, subject, at, address FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;

-- Wherever an app's update being put back is told, these are too.
UPDATE alert_destinations SET kinds = kinds || ',stack_put_back,stack_waiting'
 WHERE (',' || kinds || ',') LIKE '%,update_put_back,%';
