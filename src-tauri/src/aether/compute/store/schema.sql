-- Format 1, step 1. Append-only upgrades within a format must supply defaults for old writers.
PRAGMA application_id = 1097159278;
CREATE TABLE IF NOT EXISTS compute_projects (
    project_id TEXT PRIMARY KEY, location_key TEXT NOT NULL UNIQUE
) STRICT;
CREATE TABLE IF NOT EXISTS run_specs (
    spec_sha TEXT PRIMARY KEY, body TEXT NOT NULL, expires_ms INTEGER NOT NULL,
    approval TEXT, approved_ms INTEGER, account TEXT
) STRICT;
CREATE TABLE IF NOT EXISTS runs (
    run_id TEXT PRIMARY KEY, project_id TEXT NOT NULL REFERENCES compute_projects,
    spec_sha TEXT NOT NULL UNIQUE REFERENCES run_specs, destination TEXT NOT NULL,
    commit_sha TEXT NOT NULL, recipe TEXT NOT NULL, state TEXT NOT NULL,
    desired TEXT NOT NULL DEFAULT 'run', outcome TEXT,
    created_ms INTEGER NOT NULL, changed_ms INTEGER NOT NULL, revision INTEGER NOT NULL DEFAULT 1,
    CHECK ((state = 'ended') = (outcome IS NOT NULL))
) STRICT;
CREATE INDEX IF NOT EXISTS runs_recent ON runs(project_id, created_ms DESC);
CREATE TABLE IF NOT EXISTS attempts (
    run_id TEXT NOT NULL REFERENCES runs, attempt INTEGER NOT NULL CHECK (attempt > 0),
    owner TEXT NOT NULL, epoch INTEGER NOT NULL, handle TEXT, state TEXT NOT NULL,
    created_ms INTEGER NOT NULL, ended_ms INTEGER, receipt TEXT, receipt_sha TEXT,
    PRIMARY KEY(run_id, attempt)
) STRICT;
CREATE UNIQUE INDEX IF NOT EXISTS one_live_attempt ON attempts(run_id) WHERE ended_ms IS NULL;
CREATE TABLE IF NOT EXISTS run_events (
    run_id TEXT NOT NULL REFERENCES runs, revision INTEGER NOT NULL,
    at_ms INTEGER NOT NULL, kind TEXT NOT NULL,
    PRIMARY KEY(run_id, revision)
) STRICT;
PRAGMA user_version = 101;
