-- #498: a made-up half-finished sign-in ('code_decoy'), handed to someone who
-- typed a wrong password for an account with two-factor that is over its
-- wrong-password limit. It looks like the real one and never accepts a code,
-- so the limit can't be used to learn whether a password was right.
-- SQLite can't change a CHECK, so the table is made again.
CREATE TABLE pending_logins_new (
    token_hash BLOB PRIMARY KEY NOT NULL,
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    needs      TEXT NOT NULL CHECK (needs IN ('code', 'set_up', 'code_decoy')),
    expires_at INTEGER NOT NULL
) STRICT, WITHOUT ROWID;
INSERT INTO pending_logins_new SELECT token_hash, account_id, needs, expires_at FROM pending_logins;
DROP TABLE pending_logins;
ALTER TABLE pending_logins_new RENAME TO pending_logins;
