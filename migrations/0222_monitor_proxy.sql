-- A web check can ask through an HTTP proxy ("http://192.0.2.9:3128", no
-- password). Empty: asked directly.
ALTER TABLE monitors ADD COLUMN proxy TEXT NOT NULL DEFAULT '' CHECK (length(proxy) <= 200);
