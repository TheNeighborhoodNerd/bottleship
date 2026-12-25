-- A passkey used to confirm one high-risk change (#514): when, until that
-- change is made. Used once, then cleared.
ALTER TABLE sessions ADD COLUMN passkey_proof_at INTEGER;
