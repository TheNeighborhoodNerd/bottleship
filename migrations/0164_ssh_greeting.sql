-- What an SSH server said first on port 22 (Scanopy port, P3a): its
-- identification line, like 'SSH-2.0-OpenSSH_9.6p1 Ubuntu-3ubuntu13.5',
-- checked as printable ASCII (ghostship_proto::services::ssh_greeting).
-- Kept raw so a newer Recog file reads old lines too. NULL on other ports and
-- when the machine's Ghostship didn't send one.
ALTER TABLE network_ports ADD COLUMN greeting TEXT
    CHECK (greeting IS NULL OR (port = 22 AND length(greeting) <= 255));
