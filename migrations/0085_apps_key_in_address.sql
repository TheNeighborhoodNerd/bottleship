-- A phone app's API key in the web address (`?apikey=` / `?api_key=`) is
-- taken only when the admin turns it on for that app (#197): keys in an
-- address end up in logs and browser history. The `X-Api-Key` header always
-- works. Off for every app, including ones that already have a key.
ALTER TABLE apps ADD COLUMN key_in_address INTEGER NOT NULL DEFAULT 0
    CHECK (key_in_address IN (0, 1));
