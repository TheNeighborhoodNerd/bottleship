-- Full themes downloaded from the signed list (0.0.6): what the checked
-- package held, each file as it was. Times are whole seconds since 1970 (UTC).
CREATE TABLE downloaded_themes (
    key          TEXT PRIMARY KEY NOT NULL CHECK (length(key) BETWEEN 1 AND 32),
    manifest     TEXT NOT NULL,
    about        TEXT NOT NULL,
    licence      TEXT NOT NULL,
    scene        TEXT NOT NULL,
    css          TEXT NOT NULL,
    dark_css     TEXT,
    sets         TEXT NOT NULL,
    installed_at INTEGER NOT NULL
) STRICT;

CREATE TABLE downloaded_theme_files (
    theme TEXT NOT NULL REFERENCES downloaded_themes (key) ON DELETE CASCADE,
    kind  TEXT NOT NULL CHECK (kind IN ('art', 'font', 'preview')),
    name  TEXT NOT NULL,
    data  BLOB NOT NULL,
    PRIMARY KEY (theme, kind, name)
) STRICT;
