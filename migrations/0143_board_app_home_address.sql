-- A second address for an app that people on the home network open (#522
-- follow-up, Organizr's "local" address). Empty: everyone uses the address.
ALTER TABLE board_apps ADD COLUMN home_address TEXT NOT NULL DEFAULT ''
    CHECK (length(home_address) <= 2000);
