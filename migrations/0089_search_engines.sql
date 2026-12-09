-- Step s64 (64g, f162): search engines for the search page and dialog. One
-- list for every site. `!yt cats` searches with the engine whose keyword is yt.
CREATE TABLE search_engines (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL CHECK (length(name) BETWEEN 1 AND 64),
    -- Typed after an exclamation mark.
    keyword TEXT NOT NULL UNIQUE CHECK (length(keyword) BETWEEN 1 AND 8 AND keyword NOT GLOB '*[^a-z0-9]*'),
    -- An http:// or https:// address with %s where the words go.
    template TEXT NOT NULL CHECK (length(template) <= 500 AND instr(template, '%s') > 0),
    -- Offered for words that name no engine. At most one.
    is_default INTEGER NOT NULL DEFAULT 0 CHECK (is_default IN (0, 1))
) STRICT;
CREATE UNIQUE INDEX search_engines_one_default ON search_engines (is_default) WHERE is_default = 1;
INSERT INTO search_engines (name, keyword, template, is_default) VALUES
    ('DuckDuckGo', 'ddg', 'https://duckduckgo.com/?q=%s', 1),
    ('Google', 'g', 'https://www.google.com/search?q=%s', 0),
    ('YouTube', 'yt', 'https://www.youtube.com/results?search_query=%s', 0);
