use super::error::StagingError;
use super::schema::PartitionEntry;
use persistence_source::staging::CatalogMerge;
use rusqlite::Connection;
use std::sync::atomic::AtomicBool;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub(super) struct PartitionMergeStats {
    pub staging_rows: u64,
    pub merged_rows: u64,
    pub ignored_rows: u64,
}

pub(super) fn merge_partition(
    catalog: &mut CatalogMerge,
    staging_conn: &Connection,
    partition: &PartitionEntry,
    cancel: &AtomicBool,
) -> Result<PartitionMergeStats, StagingError> {
    let staging_rows = count_staging_rows(staging_conn, partition.index)?;
    let merged_rows = catalog
        .append_partition(staging_conn, partition.index, &partition.name, cancel)
        .map_err(StagingError::from)?;

    Ok(PartitionMergeStats {
        staging_rows,
        merged_rows,
        ignored_rows: staging_rows.saturating_sub(merged_rows),
    })
}

fn count_staging_rows(
    staging_conn: &Connection,
    partition_index: usize,
) -> Result<u64, StagingError> {
    staging_conn
        .query_row("SELECT COUNT(*) FROM file_entries", [], |row| {
            row.get::<_, i64>(0)
        })
        .map(|count| count as u64)
        .map_err(|error| {
            StagingError::Other(format!("Count staging rows {partition_index}: {error}"))
        })
}
