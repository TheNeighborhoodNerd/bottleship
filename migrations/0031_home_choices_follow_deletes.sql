-- Home's choices forget what is deleted (2026-11-12 build review, redone for
-- the homepage of 2026-11-17).
--
-- Settings -> Homepage stores words like `page:5`. Row numbers are reused
-- (the tables have no AUTOINCREMENT), so after page 5 is deleted a new page
-- could get number 5 and silently become someone's Home. When a page,
-- dashboard, subdomain or app is deleted, every audience whose Home pointed
-- at it goes back to its default: the sign-in screen for visitors,
-- Bottleship Home for everyone else.

CREATE TRIGGER home_choice_page_gone AFTER DELETE ON pages
BEGIN
    UPDATE settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'page:' || OLD.id;
END;

CREATE TRIGGER home_choice_dashboard_gone AFTER DELETE ON dashboards
BEGIN
    UPDATE settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'dashboard:' || OLD.id;
END;

CREATE TRIGGER home_choice_site_gone AFTER DELETE ON sites
BEGIN
    UPDATE settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'site:' || OLD.id;
END;

CREATE TRIGGER home_choice_app_gone AFTER DELETE ON apps
BEGIN
    UPDATE settings
       SET value = CASE key WHEN 'home_visitors' THEN 'signin' ELSE 'builtin' END
     WHERE key IN ('home_visitors', 'home_users', 'home_power_users', 'home_super_users', 'home_admins')
       AND value = 'app:' || OLD.id;
END;
