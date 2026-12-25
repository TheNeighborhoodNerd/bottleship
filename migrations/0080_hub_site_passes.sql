-- One-time tickets and passes that let someone signed in on the main domain
-- be signed in on another site's domain too (step 48d). Built like
-- `site_passes`: a ticket lasts a minute, works once, for one site and one
-- browser; the pass it gives is tied to the main domain's login, so signing
-- out there (which deletes the session) ends it, and removing the site does
-- too.
CREATE TABLE hub_site_passes (
    token_hash   BLOB PRIMARY KEY NOT NULL,
    kind         TEXT NOT NULL CHECK (kind IN ('ticket', 'pass')),
    hub_site_id  INTEGER NOT NULL REFERENCES hub_sites (id) ON DELETE CASCADE,
    session_hash BLOB NOT NULL REFERENCES sessions (token_hash) ON DELETE CASCADE,
    -- Tickets only: where on the site to go once the pass is set.
    return_path  TEXT,
    expires_at   INTEGER NOT NULL,
    -- Tickets only: the fingerprint of the browser's value (see `web::bind`).
    bound_to     BLOB,
    -- Tickets only: when it was swapped, and the pass it gave.
    used_at      INTEGER,
    issued_pass  BLOB
) STRICT, WITHOUT ROWID;

CREATE INDEX hub_site_passes_by_session ON hub_site_passes (session_hash);
