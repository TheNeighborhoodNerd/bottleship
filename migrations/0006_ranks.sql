-- Organizr-style ranks (2026-11-12): the same ladder names as
-- Organizr has. A Co-Admin isn't the original Admin.
--
--   Admin       the person who installed Bottleship (accounts.owner = 1)
--   Co-Admin    any other admin (accounts.role = 'admin')
--   Super User  \
--   Power User   } signed-in people (accounts.role = 'member'), in this
--   User        /  column
--
-- A rank is a level: a website can be open to "Power Users and above".

ALTER TABLE accounts ADD COLUMN rank TEXT NOT NULL DEFAULT 'user'
    CHECK (rank IN ('super_user', 'power_user', 'user'));

-- For a website open to signed-in people (sites.visibility = 'signed_in'):
-- the lowest rank that may open it. 'user' means anyone signed in.
ALTER TABLE sites ADD COLUMN min_rank TEXT NOT NULL DEFAULT 'user'
    CHECK (min_rank IN ('super_user', 'power_user', 'user'));
