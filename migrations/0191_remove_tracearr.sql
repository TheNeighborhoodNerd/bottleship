-- Tracearr support was taken out (2026-12-17): it is about media streams,
-- and Bottleship is about website safety and server upkeep. The code is kept
-- in the project's archive folder (tracearr/) in case it comes back.
--
-- A saved Tracearr connection can no longer be read, so it is removed, and
-- with it the key sealed for it (its saved reads go with it). A board item
-- that named it keeps its place and reads "unavailable", as for any app that
-- is gone. An older app tile for Tracearr keeps its place too, with its key
-- forgotten, and says the same.
-- Migrations run with foreign keys off, so ON DELETE CASCADE / SET NULL do
-- not fire here: do by hand what they would, for every table that points at
-- app_connections, before the connection itself goes.
DELETE FROM connection_reads
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM invite_app_options
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM invite_apps
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM app_requests
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM app_accounts
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM home_backdrop_sources
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM welcome_steps
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
UPDATE widgets SET connection_id = NULL
 WHERE connection_id IN (SELECT id FROM app_connections WHERE kind = 'tracearr');
DELETE FROM app_connections WHERE kind = 'tracearr';
UPDATE widgets
   SET secret = NULL, result = NULL, fetched_at = NULL, problem = 'unavailable'
 WHERE service = 'tracearr';
-- The privacy page's marks for an app are about an app Bottleship lists.
DELETE FROM privacy_app_marks WHERE app_key = 'tracearr';
