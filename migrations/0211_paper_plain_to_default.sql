-- Migration 211. Paper and Plain are removed (decided 2026-12-20:
-- they are no longer needed). A look on
-- either moves to Default with no colour set, on every site and in both
-- rows: the live look (1) and the one Undo goes back to (2). The accent,
-- font, corners and motion stay as they were. A person's own colour set that
-- only Plain had (its eight sets, once eight themes of their own) is cleared,
-- so their account page shows no set that no theme has.
UPDATE site_looks
SET theme = 'standard', colour_set = NULL
WHERE theme IN ('paper', 'plain');
UPDATE accounts
SET colour_set = NULL
WHERE colour_set IN ('slate', 'meadow', 'blossom', 'lavender', 'ember', 'tide', 'sunshine', 'cherry');
