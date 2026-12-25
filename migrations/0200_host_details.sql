-- What kind of machine a host is (its distribution, processor, threads), as
-- its Ghostship said in the hello: a small JSON object, empty from an older one.
ALTER TABLE machines ADD COLUMN details TEXT NOT NULL DEFAULT '';
