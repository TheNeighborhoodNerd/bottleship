-- Issue #60: an uptime check may ask a chosen page on the app's own address
-- (its health page) instead of the front page, and may want a word in the
-- answer. NULL `path`: the app's integration's health page if it has one,
-- otherwise the front page. `expect` is only read with a chosen `path`.
ALTER TABLE monitors ADD COLUMN path TEXT
    CHECK (path IS NULL OR (length(path) BETWEEN 1 AND 512 AND substr(path, 1, 1) = '/'));
ALTER TABLE monitors ADD COLUMN expect TEXT
    CHECK (expect IS NULL OR length(expect) BETWEEN 1 AND 64);
