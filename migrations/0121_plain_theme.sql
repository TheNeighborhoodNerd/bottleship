-- Migration 121. The eight plain colour themes are folded into one theme,
-- Plain, with a colour set for each (#470, 2026-12-04: "Fold themes").
-- A look that used one now uses Plain with the set of the same key, so
-- nobody's colours change. Both rows move: the live look (1) and the one
-- Undo goes back to (2).
UPDATE site_looks
SET colour_set = theme, theme = 'plain'
WHERE theme IN ('slate', 'meadow', 'blossom', 'lavender', 'ember', 'tide', 'sunshine', 'cherry');
