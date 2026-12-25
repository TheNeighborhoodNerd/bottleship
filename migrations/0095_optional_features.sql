-- Optional features, off by default (#301). Four extras get a switch in
-- Settings -> Optional features. A new install starts with all four off; one
-- that already uses a feature keeps it on, so nothing stops working on
-- upgrade. "1" is on, "0" is off.
INSERT OR IGNORE INTO settings (key, value)
SELECT 'feature_security',
       CASE WHEN EXISTS (SELECT 1 FROM machines WHERE ',' || allowed || ',' LIKE '%,suricata,%')
                 OR EXISTS (SELECT 1 FROM security_alerts)
                 OR EXISTS (SELECT 1 FROM security_alert_counts)
                 OR EXISTS (SELECT 1 FROM suricata_health)
                 OR EXISTS (SELECT 1 FROM security_mutes)
            THEN '1' ELSE '0' END;

INSERT OR IGNORE INTO settings (key, value)
SELECT 'feature_metrics',
       CASE WHEN EXISTS (SELECT 1 FROM scrape_tokens) THEN '1' ELSE '0' END;

INSERT OR IGNORE INTO settings (key, value)
SELECT 'feature_git',
       CASE WHEN EXISTS (SELECT 1 FROM git_sources) THEN '1' ELSE '0' END;

INSERT OR IGNORE INTO settings (key, value)
SELECT 'feature_contact',
       CASE WHEN EXISTS (SELECT 1 FROM contact_messages)
                 OR EXISTS (SELECT 1 FROM pages WHERE instr(body, '{{contact form}}') > 0)
            THEN '1' ELSE '0' END;
