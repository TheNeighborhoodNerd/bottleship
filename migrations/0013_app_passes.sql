-- Per-app gate cookies (security review, 2026-11-13; agreed the same day).
--
-- The gate cookie used to be set for the whole domain, so every subdomain
-- got it: also Jellyfin, Plex and any app outside the gate, where anyone
-- holding a copy could open every gated app as that person. Now each gated
-- app gets its own pass, the way private websites do (migration 0005): a
-- one-minute ticket from Bottleship's own address, swapped at the app's address
-- (`/.bottleship/pass`) for a cookie only that address is sent.
--
-- All times are whole seconds since 1970 (UTC).

CREATE TABLE app_passes (
    token_hash   BLOB PRIMARY KEY NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('ticket', 'pass')),
    app_id       INTEGER NOT NULL REFERENCES apps (id) ON DELETE CASCADE,
    -- The Bottleship login it came from: signing out there closes the app too.
    session_hash BLOB NOT NULL REFERENCES sessions (token_hash) ON DELETE CASCADE,
    -- Tickets only: where in the app to go once the pass is set.
    return_path  TEXT,
    expires_at   INTEGER NOT NULL
) STRICT, WITHOUT ROWID;

-- Every old shared gate cookie stops working at once. (The column stays:
-- removing it would mean rebuilding the sessions table.)
DROP INDEX sessions_by_gate;
UPDATE sessions SET gate_hash = NULL;
