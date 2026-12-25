-- Step 44b: until when a machine lets Bottleship change what it allows (as
-- its Ghostship reported; Ghostship itself decides).
ALTER TABLE machines ADD COLUMN unlocked_until INTEGER;
