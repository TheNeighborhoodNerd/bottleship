-- A welcome step can be for the members given one app (Wizarr's per-app
-- steps, Task 20). Empty: for everyone. A step goes when its connection does.
ALTER TABLE welcome_steps
    ADD COLUMN connection_id INTEGER REFERENCES app_connections (id) ON DELETE CASCADE;
