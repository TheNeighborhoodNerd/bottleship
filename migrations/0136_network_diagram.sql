-- "My diagram" on the Network page (Homelable-style, #521 follow-up): where an
-- admin put each device, and how it is drawn. Positions are in a 1000 by 600
-- box. A device that is forgotten leaves the diagram too.
CREATE TABLE network_diagram (
    mac   TEXT PRIMARY KEY NOT NULL REFERENCES network_devices (mac) ON DELETE CASCADE,
    x     INTEGER NOT NULL CHECK (x BETWEEN 0 AND 1000),
    y     INTEGER NOT NULL CHECK (y BETWEEN 0 AND 600),
    style TEXT NOT NULL DEFAULT 'box' CHECK (style IN ('box', 'round', 'pill', 'small'))
) STRICT;
