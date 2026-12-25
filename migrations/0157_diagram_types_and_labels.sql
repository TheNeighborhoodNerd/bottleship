-- "My diagram" extras (0.0.4): the kind of thing a device is, when the admin
-- chose it (empty: take it from what the network says), and a short label on
-- the line to the device it connects to ("1G", "VLAN 20").
ALTER TABLE network_diagram ADD COLUMN kind TEXT
    CHECK (kind IS NULL OR kind IN ('router', 'switch', 'access_point', 'server', 'computer', 'phone', 'storage', 'tv', 'printer', 'other'));
ALTER TABLE network_diagram ADD COLUMN link_label TEXT
    CHECK (link_label IS NULL OR length(link_label) BETWEEN 1 AND 16);
