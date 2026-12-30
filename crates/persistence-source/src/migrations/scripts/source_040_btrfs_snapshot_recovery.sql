CREATE TABLE filesystem_recovery_scans_new (
    id TEXT PRIMARY KEY NOT NULL,
    data_source_id TEXT NOT NULL,
    partition_index INTEGER NOT NULL CHECK (partition_index >= 0),
    filesystem_type TEXT NOT NULL CHECK (filesystem_type IN ('ext4', 'xfs', 'ntfs', 'btrfs')),
    filesystem_uuid TEXT,
    parser_version TEXT NOT NULL,
    log_kind TEXT NOT NULL CHECK (log_kind IN ('internal_journal', 'internal_log', 'btrfs_snapshots')),
    snapshot_identity_sha256 TEXT NOT NULL CHECK (
        length(snapshot_identity_sha256) = 64
        AND snapshot_identity_sha256 NOT GLOB '*[^0-9a-f]*'
    ),
    state TEXT NOT NULL CHECK (state IN ('complete', 'partial', 'failed')),
    transaction_count INTEGER NOT NULL DEFAULT 0 CHECK (transaction_count >= 0),
    candidate_count INTEGER NOT NULL DEFAULT 0 CHECK (candidate_count >= 0),
    warnings_json TEXT NOT NULL DEFAULT '[]' CHECK (json_valid(warnings_json)),
    started_at TEXT NOT NULL,
    completed_at TEXT NOT NULL,
    FOREIGN KEY (data_source_id) REFERENCES data_sources(id) ON DELETE CASCADE,
    UNIQUE (data_source_id, partition_index, parser_version, snapshot_identity_sha256)
);
INSERT INTO filesystem_recovery_scans_new SELECT * FROM filesystem_recovery_scans;

-- The migration transaction keeps foreign keys enabled. Preserve both levels
-- of dependent rows across replacement of the parent and its CHECK constraints.
CREATE TABLE recovery_ranges_040 AS SELECT * FROM deleted_file_recovery_ranges;
CREATE TABLE recovery_items_040 AS SELECT * FROM deleted_file_recoveries;
CREATE TABLE recovery_issues_040 AS SELECT * FROM filesystem_recovery_issues;
DELETE FROM deleted_file_recovery_ranges;
DELETE FROM deleted_file_recoveries;
DELETE FROM filesystem_recovery_issues;
DROP TABLE filesystem_recovery_scans;
ALTER TABLE filesystem_recovery_scans_new RENAME TO filesystem_recovery_scans;
CREATE INDEX idx_filesystem_recovery_scans_source
ON filesystem_recovery_scans(data_source_id, partition_index, completed_at DESC);

INSERT INTO deleted_file_recoveries SELECT * FROM recovery_items_040;
INSERT INTO deleted_file_recovery_ranges SELECT * FROM recovery_ranges_040;
INSERT INTO filesystem_recovery_issues SELECT * FROM recovery_issues_040;
DROP TABLE recovery_ranges_040;
DROP TABLE recovery_items_040;
DROP TABLE recovery_issues_040;
