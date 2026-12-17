-- Visit counts get a switch (privacy decision 1, 2026-12-11): a new install
-- starts with them off, and an install that already counted visits, counted
-- links or funnels keeps counting.
INSERT OR IGNORE INTO settings (key, value)
SELECT 'feature_visits',
       CASE WHEN EXISTS (SELECT 1 FROM visits_daily)
              OR EXISTS (SELECT 1 FROM visit_links)
              OR EXISTS (SELECT 1 FROM visit_funnels)
            THEN '1' ELSE '0' END;
