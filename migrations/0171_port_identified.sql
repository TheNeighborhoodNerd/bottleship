-- Whether this port answered as its usual app when asked its one question
-- (Scanopy port, P3b: ghostship_proto::services::APP_QUESTIONS), from a
-- machine whose host allows `identify`. 0 when not asked or not matched.
ALTER TABLE network_ports ADD COLUMN identified INTEGER NOT NULL DEFAULT 0
    CHECK (identified IN (0, 1));
