-- Boards made before 0.0.4 have the old ten columns; new boards have twenty.
-- Each such Base layout gets twenty, with every place and size doubled, so
-- each item stays exactly where it was and as big as it was (two new cells
-- and the gap between them are as wide as one old cell). A layout holding
-- anything over 12 cells tall is left as it is: doubled it would pass the 24
-- a place can be. Mobile and custom layouts are left alone.
CREATE TEMP TABLE finer AS
    SELECT id, dashboard_id FROM board_layouts AS l
    WHERE role = 'base' AND columns = 10
      AND NOT EXISTS (SELECT 1 FROM board_item_places
                      WHERE layout_id = l.id AND (w > 12 OR h > 12 OR x > 11 OR y > 16383))
      AND NOT EXISTS (SELECT 1 FROM board_section_places
                      WHERE layout_id = l.id AND (w > 12 OR h > 12 OR x > 11 OR y > 16383));
UPDATE board_item_places SET x = x * 2, y = y * 2, w = w * 2, h = h * 2
    WHERE layout_id IN (SELECT id FROM finer);
UPDATE board_section_places SET x = x * 2, y = y * 2, w = w * 2, h = h * 2
    WHERE layout_id IN (SELECT id FROM finer);
UPDATE board_layouts SET columns = 20 WHERE id IN (SELECT id FROM finer);
-- So the board's cached stylesheet is fetched again.
UPDATE dashboards SET changes = changes + 1 WHERE id IN (SELECT dashboard_id FROM finer);
DROP TABLE finer;
