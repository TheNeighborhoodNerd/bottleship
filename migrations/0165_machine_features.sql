-- Ghostship-gated menus (stage 3, task 1): the feature words each machine's
-- Ghostship said it has in its last hello, comma-joined. Empty for an older
-- Ghostship that sends none (it can do what Ghostship 0.0.2 could).
ALTER TABLE machines ADD COLUMN features TEXT NOT NULL DEFAULT '' CHECK (length(features) <= 1000);
