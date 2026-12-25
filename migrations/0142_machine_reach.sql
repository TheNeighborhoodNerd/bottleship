-- The address other machines use to reach this machine's apps (#522): a
-- host name or number the admin typed, for when the name the machine calls
-- itself doesn't resolve from where Bottleship is. Empty: use its own name.
ALTER TABLE machines ADD COLUMN reach TEXT NOT NULL DEFAULT '' CHECK (length(reach) <= 253);
