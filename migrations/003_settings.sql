-- What the owner sets on otto's page: one row. A setting is null until it's
-- set there, and otto then uses what it was started with.
CREATE TABLE settings (
    id INTEGER PRIMARY KEY CHECK (id = 1),
    -- Minutes between asking GitHub for new releases.
    check_minutes INTEGER,
    -- Minutes otto waits for one deploy's result.
    deploy_wait_minutes INTEGER,
    -- Releases listed for each app, newest first.
    builds_listed INTEGER,
    -- Whether Deploy and Roll back say what will happen first: 0 or 1.
    ask_before_deploy INTEGER,
    theme_color TEXT
) STRICT;

INSERT INTO settings (id) VALUES (1);
