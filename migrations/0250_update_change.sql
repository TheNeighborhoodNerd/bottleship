-- What the images behind a waiting update say about themselves, for the
-- "What is changing" screen: the version here, the newer one, the day it was
-- built and the project page. All of it is the image maker's words.
ALTER TABLE container_updates ADD COLUMN version_here TEXT CHECK (version_here IS NULL OR length(version_here) <= 64);
ALTER TABLE container_updates ADD COLUMN version_new TEXT CHECK (version_new IS NULL OR length(version_new) <= 64);
ALTER TABLE container_updates ADD COLUMN built TEXT CHECK (built IS NULL OR length(built) <= 10);
ALTER TABLE container_updates ADD COLUMN project TEXT CHECK (project IS NULL OR length(project) <= 200);
