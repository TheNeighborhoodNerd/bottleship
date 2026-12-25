-- Why Ghostship couldn't read the containers the last time (#520). The
-- list beside it is the last good one. NULL: nothing wrong.
ALTER TABLE machines ADD COLUMN containers_problem TEXT
    CHECK (containers_problem IS NULL OR length(containers_problem) <= 300);
