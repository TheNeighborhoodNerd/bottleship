-- Phone apps for an app behind the gate (2026-11-13): "If Bottleship has
-- their API key, seems like they are supposed to be there." A request
-- carrying the app's own API key (nzb360, LunaSea) passes the gate without
-- a Bottleship sign-in; without it, nothing reaches the app. Stored only as a
-- fingerprint (SHA-256), like Bottleship's other secrets. NULL: no key given.
ALTER TABLE apps ADD COLUMN api_key_hash BLOB;
