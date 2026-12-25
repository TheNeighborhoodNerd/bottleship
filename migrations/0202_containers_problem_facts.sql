-- What Ghostship found at a socket it may not open (#549): the facts it sent
-- after the reason, as JSON, kept apart from the sentence in
-- `containers_problem` (which stays within its own 300-character limit).
-- NULL: none. Cleared with the problem.
ALTER TABLE machines ADD COLUMN containers_problem_facts TEXT
    CHECK (containers_problem_facts IS NULL OR length(containers_problem_facts) <= 900);
