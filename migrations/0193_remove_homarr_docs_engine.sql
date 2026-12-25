-- Homarr's own built-in "Homarr Docs" search was carried over by the Homarr
-- import. It is Homarr's, not the owner's: take it away. If it was the
-- default, no engine is the default (none is picked for the owner).
-- Any scheme, and homarr.dev's own subdomains, as the importer skips them.
DELETE FROM search_engines
 WHERE template LIKE 'http://homarr.dev/%'
    OR template LIKE 'https://homarr.dev/%'
    OR template LIKE 'http://%.homarr.dev/%'
    OR template LIKE 'https://%.homarr.dev/%';
