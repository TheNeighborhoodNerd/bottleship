-- A one-time ticket that comes back a second time cancels the pass it gave
-- (2026-11-14: "use best practice"; the rule for one-time sign-in codes
-- in OAuth, RFC 6749 section 4.1.2 and RFC 9700: a code used twice may have
-- been stolen, so what it gave is taken back). A used ticket is no longer
-- deleted at once: it is kept, marked used, with the fingerprint of the
-- pass it gave (if any), for as long as that pass could last. It can never
-- be swapped again (only unused tickets are), and it goes when the login
-- behind it does.

ALTER TABLE site_passes ADD COLUMN used_at INTEGER;
ALTER TABLE site_passes ADD COLUMN issued_pass BLOB;
ALTER TABLE app_passes ADD COLUMN used_at INTEGER;
ALTER TABLE app_passes ADD COLUMN issued_pass BLOB;
