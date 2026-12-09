-- The Look page applies a look at once, with Undo instead of a preview
-- (2026-11-20). Row 2 of `site_looks` was the draft being previewed; it
-- is now the look as it was before the last Apply, which Undo puts back.
-- A draft left from before this would otherwise look like something to go
-- back to, so it goes.
DELETE FROM site_looks WHERE id = 2;
