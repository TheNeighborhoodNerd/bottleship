-- DNS checks of more than addresses (0.0.4, task 23): which record is asked
-- for (empty: A, an IPv4 address, as every check before this one), and what
-- one of the answers has to contain (empty: any answer will do).
ALTER TABLE port_checks ADD COLUMN record TEXT
    CHECK (record IS NULL OR (kind = 'dns' AND record IN ('AAAA', 'CNAME', 'MX', 'TXT')));
ALTER TABLE port_checks ADD COLUMN wanted TEXT
    CHECK (wanted IS NULL OR (kind = 'dns' AND length(wanted) BETWEEN 1 AND 255));
