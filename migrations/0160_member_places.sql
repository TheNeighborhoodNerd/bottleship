-- Where each member signed in from (privacy decision 9, 2026-12-11): the full
-- address, device and app are kept for 30 days, then blanked; the country is
-- kept for 365 days, then the row is deleted. An admin can shorten both
-- (settings member_full_days and member_place_days), never lengthen them.
CREATE TABLE member_places (
    id         INTEGER PRIMARY KEY,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    at         INTEGER NOT NULL,
    address    TEXT CHECK (address IS NULL OR length(address) <= 45),
    device     TEXT CHECK (device IS NULL OR length(device) <= 80),
    app        TEXT CHECK (app IS NULL OR length(app) <= 40),
    country    TEXT CHECK (country IS NULL OR length(country) = 2)
) STRICT;
CREATE INDEX member_places_by_account ON member_places (account_id, at);
