-- An admin chose the letter for an app ("Use the standard icon", or an icon
-- left unticked in an import): no icon is looked for by itself (#673). One
-- taken away before this can't be told from an app that never got one.
ALTER TABLE board_apps ADD COLUMN letter_chosen INTEGER NOT NULL DEFAULT 0
    CHECK (letter_chosen IN (0, 1));
ALTER TABLE apps ADD COLUMN letter_chosen INTEGER NOT NULL DEFAULT 0
    CHECK (letter_chosen IN (0, 1));
