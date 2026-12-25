-- Step 50a (f143): Suricata's alerts and health, as a machine's Ghostship
-- reads them (only with "suricata" allowed by the machine itself). Kept here
-- for the Security page (50b). Not for plugins, the API or any token.

-- One row per alert Ghostship sent: the first of each rule and source address
-- in an hour. Repeats within that hour add to `times`. Text is plain (no
-- control characters, at most 256 characters) but untrusted: escape it when
-- it is shown. Kept 30 days.
CREATE TABLE security_alerts (
    id           INTEGER PRIMARY KEY NOT NULL,
    machine_id   TEXT NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    kind         TEXT NOT NULL CHECK (kind IN ('alert', 'anomaly')),
    -- Suricata's time for it (Ghostship's if it had none; may be wrong).
    event_at     INTEGER NOT NULL,
    -- Bottleship's time: when it arrived, and when last seen again.
    first_at     INTEGER NOT NULL,
    last_at      INTEGER NOT NULL,
    times        INTEGER NOT NULL DEFAULT 1 CHECK (times >= 1),
    signature_id INTEGER NOT NULL CHECK (signature_id >= 0),
    signature    TEXT NOT NULL CHECK (length(signature) <= 256),
    category     TEXT NOT NULL CHECK (length(category) <= 256),
    -- 1 is the most serious; 0: none given.
    severity     INTEGER NOT NULL CHECK (severity BETWEEN 0 AND 255),
    proto        TEXT NOT NULL CHECK (length(proto) <= 256),
    -- NULL: not an address.
    src_ip       TEXT CHECK (length(src_ip) <= 64),
    src_port     INTEGER CHECK (src_port BETWEEN 0 AND 65535),
    dest_ip      TEXT CHECK (length(dest_ip) <= 64),
    dest_port    INTEGER CHECK (dest_port BETWEEN 0 AND 65535),
    in_iface     TEXT NOT NULL CHECK (length(in_iface) <= 256),
    -- Learned from the summary of time away (no addresses then).
    while_away   INTEGER NOT NULL DEFAULT 0 CHECK (while_away IN (0, 1))
) STRICT;
CREATE INDEX security_alerts_by_machine ON security_alerts (machine_id, last_at);
CREATE INDEX security_alerts_by_rule ON security_alerts (machine_id, signature_id, src_ip);
CREATE INDEX security_alerts_by_time ON security_alerts (last_at);

-- Suricata's health on each machine, from its latest report.
CREATE TABLE suricata_health (
    machine_id    TEXT PRIMARY KEY NOT NULL REFERENCES machines (id) ON DELETE CASCADE,
    -- Bottleship's time of the report.
    at            INTEGER NOT NULL,
    -- 1: no stats from Suricata for 5 minutes.
    stopped       INTEGER NOT NULL CHECK (stopped IN (0, 1)),
    quiet_seconds INTEGER NOT NULL CHECK (quiet_seconds >= 0),
    uptime        INTEGER,
    packets       INTEGER NOT NULL CHECK (packets >= 0),
    kernel_drops  INTEGER NOT NULL CHECK (kernel_drops >= 0),
    capture_drops INTEGER NOT NULL CHECK (capture_drops >= 0),
    -- NULL: Suricata didn't say.
    rules_loaded  INTEGER,
    rules_age     INTEGER,
    -- Bytes of the log Ghostship skipped because it fell too far behind
    -- (since it started reading): alerts in them were never read.
    skipped_bytes INTEGER NOT NULL DEFAULT 0 CHECK (skipped_bytes >= 0),
    -- Counted since this row was made: alerts past 100 a minute (not sent one
    -- by one), and lines Ghostship refused (too long, or not readable).
    more          INTEGER NOT NULL DEFAULT 0 CHECK (more >= 0),
    refused       INTEGER NOT NULL DEFAULT 0 CHECK (refused >= 0)
) STRICT;
