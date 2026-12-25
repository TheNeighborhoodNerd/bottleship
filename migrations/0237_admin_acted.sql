-- Asking for the password again less often (#636). When this browser last sent
-- an admin form while its sign-in or password still counted: the 10 minutes
-- run from here, up to an hour after the password itself.
ALTER TABLE sessions ADD COLUMN admin_acted_at INTEGER;
