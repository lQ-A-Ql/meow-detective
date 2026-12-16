use super::schema::staging_dir;
use std::path::Path;

/// Clean up staging directory for a data source.
pub fn cleanup_staging(case_root: &Path, data_source_id: &str) {
    let dir = staging_dir(case_root, data_source_id);
    if dir.exists() {
        checkpoint_staging_wal_files(&dir);
        if let Err(err) = std::fs::remove_dir_all(&dir) {
            tracing::warn!(
                "Failed to remove staging directory {}: {}",
                dir.display(),
                err
            );
        }
    }
}

fn checkpoint_staging_wal_files(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("db") {
            continue;
        }

        if let Err(err) = persistence_source::staging::checkpoint_workspace(&path) {
            tracing::debug!(
                "Failed to checkpoint staging WAL {}: {}",
                path.display(),
                err
            );
        }
    }
}
