-- Whether the server built what this deploy put live, instead of
-- downloading a release. Its kind stays 'deploy'.
ALTER TABLE deploys ADD COLUMN built INTEGER NOT NULL DEFAULT 0;
