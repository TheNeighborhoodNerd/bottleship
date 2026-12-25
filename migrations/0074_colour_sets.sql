-- The fun themes' colour sets (step 26, f89): the site's default set, and
-- each person's own choice. NULL means the theme's own (site) and the
-- site's choice (person). Only a-z and "-", as the colour set keys are.
ALTER TABLE site_looks ADD COLUMN colour_set TEXT
    CHECK (colour_set IS NULL OR (length(colour_set) BETWEEN 1 AND 24
           AND colour_set NOT GLOB '*[^a-z-]*'));
ALTER TABLE accounts ADD COLUMN colour_set TEXT
    CHECK (colour_set IS NULL OR (length(colour_set) BETWEEN 1 AND 24
           AND colour_set NOT GLOB '*[^a-z-]*'));
