-- #380: an app tile's own title and address are a copy of its shared app's.
-- Changes made under Board apps didn't reach them, so choosing a tile's icon
-- wrote the old copy back over the app. Bring every copy up to date.
UPDATE tiles
   SET title = (SELECT a.name FROM board_apps a WHERE a.id = tiles.board_app_id),
       address = (SELECT a.address FROM board_apps a WHERE a.id = tiles.board_app_id)
 WHERE board_app_id IS NOT NULL
   AND EXISTS (SELECT 1 FROM board_apps a WHERE a.id = tiles.board_app_id);
