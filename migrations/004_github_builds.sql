-- The run on GitHub that builds what this deploy puts live, when otto started
-- one, and its page there.
ALTER TABLE deploys ADD COLUMN github_run INTEGER;
ALTER TABLE deploys ADD COLUMN github_run_url TEXT;
-- When the build was ready and the install began, in milliseconds since the
-- Unix epoch: null while GitHub still builds. For a deploy without a build,
-- always null.
ALTER TABLE deploys ADD COLUMN installing_at INTEGER;
