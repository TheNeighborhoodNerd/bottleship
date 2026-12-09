-- #460: what visitors arrive with, as daily totals only (no address, no
-- User-Agent, no full referring address). One row per day, place, kind and
-- value, counting visitors once a day per place. Deleted with visits_daily
-- after 13 months.
CREATE TABLE visits_details (
    day      TEXT NOT NULL,
    place    TEXT NOT NULL,
    -- source, utm_source, utm_campaign, browser, system, device, entry, country
    facet    TEXT NOT NULL,
    value    TEXT NOT NULL,
    visitors INTEGER NOT NULL,
    PRIMARY KEY (day, place, facet, value)
) STRICT;
