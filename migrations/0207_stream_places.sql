-- Where streams come from (#517): the city, state and country of each play,
-- kept 30 days, only while an admin has it switched on. Never the address.
CREATE TABLE stream_places (
    id         INTEGER PRIMARY KEY,
    connection INTEGER NOT NULL REFERENCES app_connections (id) ON DELETE CASCADE,
    session    TEXT NOT NULL CHECK (length(session) <= 200),
    item       TEXT NOT NULL CHECK (length(item) <= 200),
    title      TEXT NOT NULL CHECK (length(title) <= 500),
    user       TEXT NOT NULL CHECK (length(user) <= 500),
    device     TEXT NOT NULL CHECK (length(device) <= 500),
    home       INTEGER NOT NULL CHECK (home IN (0, 1)),
    country    TEXT CHECK (length(country) = 2),
    region     TEXT CHECK (length(region) <= 500),
    city       TEXT CHECK (length(city) <= 500),
    latitude   REAL CHECK (latitude BETWEEN -90 AND 90),
    longitude  REAL CHECK (longitude BETWEEN -180 AND 180),
    state      TEXT NOT NULL CHECK (state IN ('playing', 'paused', 'buffering', 'ended')),
    started    INTEGER NOT NULL,
    seen       INTEGER NOT NULL
) STRICT;

CREATE INDEX stream_places_seen ON stream_places (seen);
CREATE INDEX stream_places_play ON stream_places (connection, session, item);
