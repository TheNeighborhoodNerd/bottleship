-- Step 44c: Ghostship machines are sources of devices too, beside app
-- connections. A source is written 'connection:<id>' or 'machine:<id>';
-- removing the connection or machine removes what it saw (triggers below).
CREATE TABLE network_seen_new (
    mac    TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    source TEXT NOT NULL CHECK (length(source) BETWEEN 9 AND 60),
    name   TEXT CHECK (name IS NULL OR length(name) <= 256),
    ips    TEXT NOT NULL DEFAULT '' CHECK (length(ips) <= 400),
    kind   TEXT CHECK (kind IS NULL OR kind IN ('router', 'switch', 'access_point', 'wired', 'wireless')),
    uplink TEXT CHECK (uplink IS NULL OR length(uplink) = 17),
    signal INTEGER CHECK (signal IS NULL OR signal BETWEEN -120 AND 0),
    seen   INTEGER NOT NULL,
    PRIMARY KEY (mac, source)
) STRICT;
INSERT INTO network_seen_new
    SELECT mac, 'connection:' || connection, name, ips, kind, uplink, signal, seen FROM network_seen;
DROP TABLE network_seen;
ALTER TABLE network_seen_new RENAME TO network_seen;
CREATE INDEX network_seen_source ON network_seen (source);

CREATE TABLE network_sources_new (
    source     TEXT PRIMARY KEY NOT NULL CHECK (length(source) BETWEEN 9 AND 60),
    first_look INTEGER,
    last_look  INTEGER NOT NULL,
    problem    TEXT CHECK (problem IS NULL OR length(problem) <= 200),
    alert_hour INTEGER NOT NULL DEFAULT 0,
    alerts     INTEGER NOT NULL DEFAULT 0
) STRICT;
INSERT INTO network_sources_new
    SELECT 'connection:' || connection, first_look, last_look, problem, alert_hour, alerts
      FROM network_sources;
DROP TABLE network_sources;
ALTER TABLE network_sources_new RENAME TO network_sources;

CREATE TRIGGER network_forget_connection AFTER DELETE ON app_connections BEGIN
    DELETE FROM network_seen WHERE source = 'connection:' || old.id;
    DELETE FROM network_sources WHERE source = 'connection:' || old.id;
END;
CREATE TRIGGER network_forget_machine AFTER DELETE ON machines BEGIN
    DELETE FROM network_seen WHERE source = 'machine:' || old.id;
    DELETE FROM network_sources WHERE source = 'machine:' || old.id;
END;
