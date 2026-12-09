-- Step 43: Cloudflare, one setting (2026-11-18): off, a tunnel, or direct
-- (dynamic DNS). Tokens are sealed; records Bottleship made are kept so it
-- only ever changes its own.
CREATE TABLE cloudflare (
    id            INTEGER PRIMARY KEY CHECK (id = 1),
    mode          TEXT NOT NULL DEFAULT 'off' CHECK (mode IN ('off', 'tunnel', 'direct')),
    token         BLOB,
    zone_id       TEXT,
    zone_name     TEXT,
    account_id    TEXT,
    tunnel_id     TEXT,
    tunnel_token  BLOB,
    caddy_address TEXT NOT NULL DEFAULT 'https://caddy:443' CHECK (length(caddy_address) <= 200),
    synced_at     INTEGER,
    problem       TEXT CHECK (problem IS NULL OR length(problem) <= 300),
    alerted       INTEGER NOT NULL DEFAULT 0 CHECK (alerted IN (0, 1)),
    public_v4     TEXT,
    public_v6     TEXT,
    -- Names skipped because someone else's record is there, comma-separated.
    left_alone    TEXT NOT NULL DEFAULT '' CHECK (length(left_alone) <= 4000),
    -- Direct mode: AAAA records too (off unless the owner asks).
    ipv6          INTEGER NOT NULL DEFAULT 0 CHECK (ipv6 IN (0, 1)),
    -- Names failed at the last sync, comma-separated, with why.
    failed        TEXT NOT NULL DEFAULT '' CHECK (length(failed) <= 4000),
    -- Names Caddy serves that no two-step admin has agreed to publish yet.
    waiting       TEXT NOT NULL DEFAULT '' CHECK (length(waiting) <= 4000)
) STRICT;
INSERT INTO cloudflare (id) VALUES (1);

CREATE TABLE cloudflare_records (
    record_id  TEXT PRIMARY KEY NOT NULL CHECK (length(record_id) <= 64),
    name       TEXT NOT NULL CHECK (length(name) <= 253),
    kind       TEXT NOT NULL CHECK (kind IN ('A', 'AAAA', 'CNAME')),
    content    TEXT NOT NULL CHECK (length(content) <= 253),
    mode       TEXT NOT NULL CHECK (mode IN ('tunnel', 'direct')),
    zone_id    TEXT NOT NULL CHECK (length(zone_id) <= 64),
    changed_at INTEGER NOT NULL,
    checked_at INTEGER NOT NULL
) STRICT;

-- Names a two-step admin agreed to publish: a name Caddy serves is put in
-- Cloudflare only once approved (sites can be added by any admin).
CREATE TABLE cloudflare_names (
    name        TEXT PRIMARY KEY NOT NULL CHECK (length(name) <= 253),
    approved_at INTEGER NOT NULL
) STRICT;

CREATE TABLE event_outbox_new (
    id      INTEGER PRIMARY KEY NOT NULL,
    kind    TEXT NOT NULL CHECK (kind IN (
                'member_joined', 'member_left', 'app_down', 'app_up',
                'backup_finished', 'backup_failed', 'edge_warning',
                'cert_expiring', 'domain_expiring', 'admin_sign_in',
                'failed_sign_ins', 'backup_stale', 'co_admin_action',
                'update_put_back', 'update_broken',
                'machine_warning', 'machine_cleared', 'bottleship_down',
                'cloudflare_problem', 'cloudflare_address')),
    subject TEXT NOT NULL CHECK (length(subject) <= 200),
    at      INTEGER NOT NULL
) STRICT;
INSERT INTO event_outbox_new SELECT * FROM event_outbox;
DROP TABLE event_outbox;
ALTER TABLE event_outbox_new RENAME TO event_outbox;
