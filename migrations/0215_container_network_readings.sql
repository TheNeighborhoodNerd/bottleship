-- How many of a container's readings in a stretch carried a network count.
-- Some engines give none for a container (Podman, on the host's network),
-- and that is "not reported", not "no traffic": such readings add nothing to
-- receive_sum and send_sum, and the average is taken over the ones that did.
-- NULL (every row made before this) means every reading had one.
ALTER TABLE container_minutes ADD COLUMN network_readings INTEGER CHECK (network_readings IS NULL OR network_readings >= 0);
ALTER TABLE container_hours ADD COLUMN network_readings INTEGER CHECK (network_readings IS NULL OR network_readings >= 0);
ALTER TABLE container_days ADD COLUMN network_readings INTEGER CHECK (network_readings IS NULL OR network_readings >= 0);
