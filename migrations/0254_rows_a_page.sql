-- How many rows a person's lists show. NULL: each list's own number. 0: all.
ALTER TABLE accounts ADD COLUMN rows_a_page INTEGER CHECK (rows_a_page IN (0, 10, 25, 50, 100));
