-- Allow words grew past 32 (the set is 64 wide since 2026-12-13): the joined
-- list no longer fits 300 characters. The column is made again with room for
-- every word, its name and contents kept (SQLite can't change a CHECK).
ALTER TABLE machines ADD COLUMN allowed_words TEXT NOT NULL DEFAULT '' CHECK (length(allowed_words) <= 2000);
UPDATE machines SET allowed_words = allowed;
ALTER TABLE machines DROP COLUMN allowed;
ALTER TABLE machines RENAME COLUMN allowed_words TO allowed;
