-- Migration 209. Pirate is replaced by two themes, Kraken and Bloodtide (decided
-- 2026-12-20: both are official themes, and they take the old Pirate
-- theme's place). A look on Pirate's Blood moon moves to
-- Bloodtide's Blood moon, the nearest match; every other Pirate look moves to
-- Kraken with its own colours. Both rows move: the live look (1) and the one
-- Undo goes back to (2). A person's own colour set that only Pirate had is
-- not one of the new theme's sets, so it is ignored like any unknown set.
UPDATE site_looks
SET theme = 'bloodtide'
WHERE theme = 'pirate' AND colour_set = 'blood-moon';
UPDATE site_looks
SET theme = 'kraken', colour_set = NULL
WHERE theme = 'pirate';
