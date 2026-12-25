-- Homelable notes and links: what an admin writes about a device, and the
-- links they draw between two devices on the Hardware Map. Both are their
-- own notes, not something the network reported; only admins see them, and
-- forgetting a device removes them.
ALTER TABLE network_devices
    ADD COLUMN notes TEXT CHECK (notes IS NULL OR length(notes) BETWEEN 1 AND 1000);

-- One link for each pair: the lower hardware address is kept first.
CREATE TABLE network_links (
    a     TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    b     TEXT NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    label TEXT CHECK (label IS NULL OR length(label) BETWEEN 1 AND 16),
    PRIMARY KEY (a, b),
    CHECK (a < b)
) STRICT;
CREATE INDEX network_links_b ON network_links (b);
