-- One-time tickets only work in the browser that asked for them (security
-- review, 2026-11-13; fix it). Before going to Bottleship for a ticket, the
-- website's or app's address gives the browser a random value in a cookie
-- and sends its fingerprint along; the ticket keeps that fingerprint here,
-- and the swap at `/.bottleship/pass` needs the matching cookie (see
-- `src/web/bind.rs`). A ticket without one (made before this change, and
-- good for a minute at most) is never accepted.

ALTER TABLE site_passes ADD COLUMN bound_to BLOB;
ALTER TABLE app_passes ADD COLUMN bound_to BLOB;
