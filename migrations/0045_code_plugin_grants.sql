-- Step 36 review (S4): a code plugin may now be granted a collection by its
-- address, so its grant goes with the collection too, as tokens' do. ("own"
-- is never a collection's address, so plugins' "own" grants stay.)
DROP TRIGGER collection_grants_go_with_it;
CREATE TRIGGER collection_grants_go_with_it AFTER DELETE ON collections
BEGIN
    DELETE FROM capability_grants
    WHERE holder_kind IN ('token', 'plugin')
      AND capability IN ('read_collection', 'write_collection')
      AND target = OLD.slug AND target != 'own';
END;
