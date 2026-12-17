-- Web page checks an admin typed in (#521): any web address, asked exactly.
CREATE TABLE web_checks (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL,
    address TEXT NOT NULL UNIQUE,
    made_at INTEGER NOT NULL
);
