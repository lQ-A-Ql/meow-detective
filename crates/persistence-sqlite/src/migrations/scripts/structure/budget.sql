CREATE TABLE storage_discovery_budget (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    steps INTEGER NOT NULL CHECK(steps BETWEEN 1 AND 16384),
    PRIMARY KEY(case_id,run_id),
    FOREIGN KEY(case_id,run_id) REFERENCES structure_runs(case_id,run_id) ON DELETE CASCADE
);
CREATE TABLE storage_discovery_views (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    view_id TEXT NOT NULL,
    PRIMARY KEY(case_id,run_id,view_id),
    FOREIGN KEY(case_id,run_id) REFERENCES storage_discovery_budget(case_id,run_id) ON DELETE CASCADE
);
CREATE TABLE storage_discovery_children (
    case_id TEXT NOT NULL,
    run_id TEXT NOT NULL,
    source_id TEXT NOT NULL,
    revision INTEGER NOT NULL,
    view_id TEXT NOT NULL,
    PRIMARY KEY(case_id,run_id,source_id,revision,view_id),
    FOREIGN KEY(case_id,run_id,view_id) REFERENCES storage_discovery_views(case_id,run_id,view_id) ON DELETE CASCADE
);
