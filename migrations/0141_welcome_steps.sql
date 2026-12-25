-- The welcome guide: pages a new member sees, one at a time, after they
-- join with an invite (from Wizarr's wizard). The same for everyone.
CREATE TABLE welcome_steps (
    id           INTEGER PRIMARY KEY NOT NULL,
    position     INTEGER NOT NULL,
    title        TEXT NOT NULL CHECK (length(title) BETWEEN 1 AND 80),
    body         TEXT NOT NULL CHECK (length(body) BETWEEN 1 AND 4000),
    -- A button under the text, with both of these or neither.
    button_label TEXT CHECK (button_label IS NULL OR length(button_label) BETWEEN 1 AND 40),
    button_url   TEXT CHECK (button_url IS NULL OR length(button_url) BETWEEN 1 AND 300),
    CHECK ((button_label IS NULL) = (button_url IS NULL))
) STRICT;
CREATE UNIQUE INDEX welcome_steps_position ON welcome_steps (position);
