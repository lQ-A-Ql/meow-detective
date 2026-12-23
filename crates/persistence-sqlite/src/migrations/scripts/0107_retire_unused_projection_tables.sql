-- Correlation snapshots still live in source.db; keep batch_jobs for governance.
DROP TABLE IF EXISTS correlation_edges_cache;
DROP TABLE IF EXISTS correlation_snapshots;
DROP TABLE batch_phases;
DROP TABLE batch_checkpoints;
