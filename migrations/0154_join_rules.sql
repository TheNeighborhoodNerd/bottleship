-- Before joining (Wizarr's "about" and "rules" steps, Task 19): a short text
-- about the server and rules a new member ticks one box to agree to. One row
-- of settings. `version` rises only when the rules text changes, so the
-- agreement records which wording the person agreed to.
CREATE TABLE join_rules (
    id      INTEGER PRIMARY KEY CHECK (id = 1),
    about   TEXT NOT NULL DEFAULT '' CHECK (length(about) <= 2000),
    rules   TEXT NOT NULL DEFAULT '' CHECK (length(rules) <= 4000),
    version INTEGER NOT NULL DEFAULT 0
) STRICT;

INSERT INTO join_rules (id) VALUES (1);

-- Nothing else is stored about the agreement: who, which version, when.
CREATE TABLE join_agreements (
    account_id INTEGER PRIMARY KEY REFERENCES accounts (id) ON DELETE CASCADE,
    version    INTEGER NOT NULL,
    agreed_at  INTEGER NOT NULL
) STRICT;
