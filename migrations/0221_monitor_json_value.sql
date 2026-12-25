-- A web check can also look inside a JSON answer: the value at a path
-- (status, data.state, items.0.ok) must be the one wanted. Empty: not asked.
ALTER TABLE monitors ADD COLUMN json_path TEXT NOT NULL DEFAULT '' CHECK (length(json_path) <= 100);
ALTER TABLE monitors ADD COLUMN json_value TEXT NOT NULL DEFAULT '' CHECK (length(json_value) <= 200);
