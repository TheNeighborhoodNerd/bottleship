-- App tile icons: the same choices as sidebar items (`ui:name`,
-- `selfhst:slug`, `upload:id`); none shows the tile as before.
ALTER TABLE tiles ADD COLUMN icon TEXT CHECK (icon IS NULL OR length(icon) <= 80);
