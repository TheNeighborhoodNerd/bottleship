-- Step 45d: accounts made in more apps.
-- The domain an app connection makes accounts under (a Matrix server name,
-- a mail domain), checked as a lower-case host name; NULL when unused.
ALTER TABLE app_connections ADD COLUMN account_domain TEXT;
-- What the member signs in to the app with (the name made there, or the
-- email for apps that sign in by email), shown on their Apps page.
ALTER TABLE app_accounts ADD COLUMN app_login TEXT;
