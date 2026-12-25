-- Migration 102. The members' machines view is gone (2026-11-28: host and
-- machine data are for admins only), so its switch goes too.
DELETE FROM settings WHERE key IN ('machines_view_members');
