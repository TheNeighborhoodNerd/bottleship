-- Ghostship, step 44a (s27): machines, their pairing codes, and their stats
-- history (f119: every reading 7 days, a daily summary 90 days).

-- A machine with Ghostship. `id` is random and not secret: Ghostship says it
-- in the clear when it connects. `ghostship_key` is its public key, set when
-- it pairs (NULL: waiting to pair).
CREATE TABLE machines (
    id            TEXT PRIMARY KEY NOT NULL CHECK (length(id) BETWEEN 8 AND 40),
    name          TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 60),
    ghostship_key BLOB CHECK (ghostship_key IS NULL OR length(ghostship_key) = 32),
    hostname      TEXT NOT NULL DEFAULT '' CHECK (length(hostname) <= 60),
    version       TEXT NOT NULL DEFAULT '' CHECK (length(version) <= 40),
    os            TEXT NOT NULL DEFAULT '' CHECK (length(os) <= 100),
    arch          TEXT NOT NULL DEFAULT '' CHECK (length(arch) <= 20),
    -- What its host allows (GHOSTSHIP_ALLOW), comma-separated, as it said.
    allowed       TEXT NOT NULL DEFAULT '' CHECK (length(allowed) <= 300),
    made_at       INTEGER NOT NULL,
    paired_at     INTEGER,
    last_seen     INTEGER,
    -- The latest container list (JSON) and when it came.
    containers    TEXT CHECK (containers IS NULL OR length(containers) <= 200000),
    containers_at INTEGER
) STRICT;

-- Each Ghostship's key belongs to one machine.
CREATE UNIQUE INDEX machines_by_key ON machines (ghostship_key) WHERE ghostship_key IS NOT NULL;

-- A pairing code waiting to be used: its id part, and the pre-shared key made
-- from its secret part (the code itself is shown once, never kept). Ten
-- minutes, five tries.
CREATE TABLE machine_codes (
    code_id    TEXT PRIMARY KEY NOT NULL CHECK (length(code_id) = 4),
    machine_id TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    psk        BLOB NOT NULL CHECK (length(psk) = 32),
    expires_at INTEGER NOT NULL,
    tries      INTEGER NOT NULL DEFAULT 0
) STRICT;

CREATE TABLE machine_stats (
    machine_id   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    at           INTEGER NOT NULL,
    cpu          REAL NOT NULL,
    memory_used  INTEGER NOT NULL,
    memory_total INTEGER NOT NULL,
    load1        REAL NOT NULL,
    uptime       INTEGER NOT NULL,
    -- JSON lists, as Ghostship sent them (capped there).
    disks        TEXT NOT NULL CHECK (length(disks) <= 20000),
    temperatures TEXT NOT NULL CHECK (length(temperatures) <= 20000)
) STRICT;
CREATE INDEX machine_stats_by_time ON machine_stats (machine_id, at);

-- One row per machine per day (UTC): averages and highs, for 90 days of graphs.
CREATE TABLE machine_stats_daily (
    machine_id  TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    day         INTEGER NOT NULL,
    cpu_avg     REAL NOT NULL,
    cpu_max     REAL NOT NULL,
    memory_avg  REAL NOT NULL,
    disk_max    REAL NOT NULL,
    temp_max    REAL,
    readings    INTEGER NOT NULL,
    PRIMARY KEY (machine_id, day)
) STRICT, WITHOUT ROWID;
