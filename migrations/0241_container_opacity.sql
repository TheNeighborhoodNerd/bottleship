-- How solid a board's containers are, apart from the cards inside them.
-- NULL: as before, clear, or like the cards when those are below 100.
ALTER TABLE dashboards ADD COLUMN container_opacity INTEGER
    CHECK (container_opacity IS NULL OR container_opacity BETWEEN 0 AND 100);
