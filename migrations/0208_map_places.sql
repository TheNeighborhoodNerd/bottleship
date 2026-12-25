-- The Map's other tabs (#517): the city of sign-ins, failed sign-ins, visits,
-- blocked tries and security alerts, kept 30 days at most, only while the
-- Map's switch is on. Never the address.
CREATE TABLE map_places (
    id        INTEGER PRIMARY KEY,
    kind      TEXT NOT NULL CHECK (kind IN ('sign_in', 'failed', 'visit', 'blocked', 'attack')),
    account   INTEGER REFERENCES accounts (id) ON DELETE CASCADE,
    what      TEXT NOT NULL CHECK (length(what) <= 300),
    country   TEXT NOT NULL CHECK (length(country) = 2),
    region    TEXT CHECK (length(region) <= 500),
    city      TEXT CHECK (length(city) <= 500),
    latitude  REAL NOT NULL CHECK (latitude BETWEEN -90 AND 90),
    longitude REAL NOT NULL CHECK (longitude BETWEEN -180 AND 180),
    last      INTEGER NOT NULL,
    times     INTEGER NOT NULL CHECK (times >= 1)
) STRICT;

CREATE INDEX map_places_last ON map_places (last);
