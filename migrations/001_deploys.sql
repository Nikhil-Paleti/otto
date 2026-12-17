-- Every deploy otto started, and what the install script said while it ran.
CREATE TABLE deploys (
    id INTEGER PRIMARY KEY,
    app TEXT NOT NULL,
    -- The release tag it installed, like main-90aac0b.
    release TEXT NOT NULL,
    -- What was running before, when otto knew.
    previous TEXT,
    kind TEXT NOT NULL CHECK (kind IN ('deploy', 'rollback')),
    by_user TEXT NOT NULL,
    -- Milliseconds since the Unix epoch.
    started_at INTEGER NOT NULL,
    finished_at INTEGER,
    -- ok: installed and healthy. rolled_back: it failed and the old version
    -- is back. broken: it failed and so did putting the old one back.
    -- refused: the script changed nothing. failed: the script stopped some
    -- other way. interrupted: otto restarted before it heard the end.
    status TEXT NOT NULL CHECK (status IN
        ('running', 'ok', 'rolled_back', 'broken', 'refused', 'failed', 'interrupted')),
    exit_code INTEGER
) STRICT;

CREATE INDEX deploys_by_app ON deploys (app, id DESC);

CREATE TABLE deploy_lines (
    deploy_id INTEGER NOT NULL REFERENCES deploys (id) ON DELETE CASCADE,
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    text TEXT NOT NULL,
    PRIMARY KEY (deploy_id, seq)
) STRICT, WITHOUT ROWID;
