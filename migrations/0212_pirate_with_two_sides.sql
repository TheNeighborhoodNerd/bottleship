-- Migration 212. Kraken and Bloodtide are one theme, Pirate, with a light and
-- a dark side (decided 2026-12-20: Kraken and Bloodtide are the light
-- and the dark version of the Pirate theme, and are not listed
-- separately). A look on either moves to Pirate, on every site and in both
-- rows: the live look (1) and the one Undo goes back to (2). The accent, font,
-- corners and motion stay. Pirate has no colour sets: each person's light or
-- dark choice, or their device, picks the side, as for Default. A person's own
-- "moonlit-sea" set, which only Kraken had, is cleared; "blood-moon" stays,
-- because Gothic has a set of that name.
UPDATE site_looks
SET theme = 'pirate', colour_set = NULL
WHERE theme IN ('kraken', 'bloodtide');
UPDATE accounts
SET colour_set = NULL
WHERE colour_set = 'moonlit-sea';
