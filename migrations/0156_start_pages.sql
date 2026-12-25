-- Where people land after signing in (Organizr's default tab, Task 21): a
-- choice per person or per group, a dashboard or an app. No row means Home.
-- `owner_id` names a group or an account, so it can't be one foreign key;
-- the triggers below take a choice away in the same statement that deletes
-- what it names, so nothing is left pointing at nothing.
CREATE TABLE start_pages (
    owner    TEXT NOT NULL CHECK (owner IN ('group', 'account')),
    owner_id INTEGER NOT NULL,
    kind     TEXT NOT NULL CHECK (kind IN ('dashboard', 'app')),
    target   INTEGER NOT NULL,
    PRIMARY KEY (owner, owner_id)
) STRICT;

CREATE TRIGGER start_pages_group_gone AFTER DELETE ON groups
BEGIN
    DELETE FROM start_pages WHERE owner = 'group' AND owner_id = OLD.id;
END;

CREATE TRIGGER start_pages_account_gone AFTER DELETE ON accounts
BEGIN
    DELETE FROM start_pages WHERE owner = 'account' AND owner_id = OLD.id;
END;

CREATE TRIGGER start_pages_dashboard_gone AFTER DELETE ON dashboards
BEGIN
    DELETE FROM start_pages WHERE kind = 'dashboard' AND target = OLD.id;
END;

CREATE TRIGGER start_pages_app_gone AFTER DELETE ON apps
BEGIN
    DELETE FROM start_pages WHERE kind = 'app' AND target = OLD.id;
END;
