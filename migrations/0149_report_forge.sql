-- Sending a report to Forgejo (#518 task 5). One row of settings (the
-- token is sealed with the key file and never shown again) and one row for
-- each report that became an issue.
CREATE TABLE report_forge (
    id           INTEGER PRIMARY KEY CHECK (id = 1),
    -- https://git.example.com/owner/repo
    repository   TEXT NOT NULL,
    sealed_token BLOB NOT NULL,
    -- 'off', 'problems' or 'all': which new reports are sent by themselves.
    automatic    TEXT NOT NULL DEFAULT 'off' CHECK (automatic IN ('off', 'problems', 'all')),
    -- 0: the person's name is left out of the issue.
    include_name INTEGER NOT NULL DEFAULT 0 CHECK (include_name IN (0, 1)),
    -- 1 private, 0 public, NULL not known yet.
    is_private   INTEGER CHECK (is_private IN (0, 1)),
    connected_at INTEGER NOT NULL,
    set_by       INTEGER REFERENCES accounts (id) ON DELETE SET NULL
) STRICT;

CREATE TABLE report_issues (
    report_id    INTEGER PRIMARY KEY NOT NULL REFERENCES reports (id) ON DELETE CASCADE,
    -- Saved before the first try, so a lost answer finds the issue again
    -- instead of making a second one.
    marker       TEXT NOT NULL,
    issue_number INTEGER,
    issue_address TEXT,
    -- 'sending' until the number is known, then what Forgejo last said.
    state        TEXT NOT NULL DEFAULT 'sending' CHECK (state IN ('sending', 'open', 'closed', 'gone')),
    made_at      INTEGER NOT NULL,
    synced_at    INTEGER NOT NULL DEFAULT 0
) STRICT;
