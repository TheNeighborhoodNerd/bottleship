-- A member's Yes or No thanks to an optional thing that touches them (privacy
-- decisions 3 and 6, 2026-12-11). One row for each member and feature: the
-- last answer, the notice they were shown (a SHA-256 of its items) and when.
-- Nothing applies to a member until they answer Yes.
CREATE TABLE privacy_choices (
    account_id INTEGER NOT NULL REFERENCES accounts (id) ON DELETE CASCADE,
    feature    TEXT NOT NULL CHECK (length(feature) <= 40),
    yes        INTEGER NOT NULL CHECK (yes IN (0, 1)),
    notice     TEXT NOT NULL CHECK (length(notice) = 64),
    at         INTEGER NOT NULL,
    PRIMARY KEY (account_id, feature)
) STRICT;
