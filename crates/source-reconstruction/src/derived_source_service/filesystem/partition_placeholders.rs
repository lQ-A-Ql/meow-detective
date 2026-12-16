//! Create catalog placeholder roots before derived-source enumeration.
use super::{ensure_not_cancelled, DerivedSourceResult};
use domain::DataSourceId;
use evidence_access::{datasource_service::PartitionRecord, file_service};
use std::{collections::HashMap, sync::atomic::AtomicBool};

pub(super) fn seed_placeholders(
    conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
    data_source_id: &DataSourceId,
    partitions: &[PartitionRecord],
    cancel_token: &AtomicBool,
) -> DerivedSourceResult<HashMap<usize, domain::FileEntryId>> {
    let mut placeholders = HashMap::new();
    for partition in partitions {
        ensure_not_cancelled(cancel_token)?;
        let root = file_service::insert_partition_placeholder_root(
            conn,
            data_source_id,
            partition.index,
            &partition.name,
            "supported",
        )?;
        placeholders.insert(partition.index, root);
    }
    Ok(placeholders)
}
