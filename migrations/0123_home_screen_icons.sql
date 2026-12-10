-- "Home-screen icons without sign-in" for each app (#499). On, an app's
-- manifest and icon files pass the gate signed out, so "Add to home screen"
-- works. The admin turns it off for an app that serves people's own files
-- (a file server, a photo gallery), where a picture could be named like an
-- icon.
ALTER TABLE apps ADD COLUMN home_screen_icons INTEGER NOT NULL DEFAULT 1
    CHECK (home_screen_icons IN (0, 1));
