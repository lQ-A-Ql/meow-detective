use std::time::Instant;

use ceph_reconstruction::import_pipeline::CephMetadataError;
use persistence_source::repositories::CephOsdDeviceBindingAggregate;
use persistence_source::repositories::CephOsdInventoryRecord;
use persistence_source::repositories::CephOsdLabelReplicaRecord;
use persistence_source::repositories::CephOsdRepo;
use persistence_source::repositories::CephRocksdbMetadataSnapshot;

use super::ceph_metadata_audit::CephMetadataAggregate;

pub(super) fn persist_probe_records(
    repo: &CephOsdRepo<'_, persistence_source::ReadWrite>,
    data_source_id: &str,
    inventory: &CephOsdInventoryRecord,
    replicas: &[CephOsdLabelReplicaRecord],
    device_binding: &CephOsdDeviceBindingAggregate,
    metadata: Option<&CephMetadataAggregate>,
) -> Result<(), CephMetadataError> {
    let started = Instant::now();
    let rss_before_mb = source_kernel::resources::current_rss_mb();
    let peak_rss_before_mb = source_kernel::resources::peak_rss_mb();
    let inventory = std::slice::from_ref(inventory);
    let bindings = std::slice::from_ref(device_binding);
    let result = match metadata {
        Some(records) => repo.replace_for_data_source_with_rocksdb_metadata_and_device_bindings(
            data_source_id,
            inventory,
            replicas,
            CephRocksdbMetadataSnapshot {
                bluefs: &records.bluefs,
                rocksdb: &records.rocksdb,
                ssts: &records.ssts,
                wals: &records.wals,
                latest_state: &records.latest_state,
                semantic: &records.semantic,
                omap: &records.omap,
            },
            bindings,
        ),
        None => repo.replace_for_data_source_with_device_bindings(
            data_source_id,
            inventory,
            replicas,
            bindings,
        ),
    };
    tracing::info!(
        data_source_id,
        inventory_id = inventory[0].id,
        semantic_object_rows = metadata.map_or(0, |records| records.semantic.objects.len()),
        semantic_checksum_rows =
            metadata.map_or(0, |records| records.semantic.checksum_chunks.len()),
        omap_scope_rows = metadata.map_or(0, |records| records.omap.scopes.len()),
        omap_directory_rows = metadata.map_or(0, |records| records.omap.directory_mappings.len()),
        omap_header_rows = metadata.map_or(0, |records| records.omap.rbd_headers.len()),
        success = result.is_ok(),
        elapsed_ms = started.elapsed().as_millis(),
        rss_before_mb,
        rss_after_mb = source_kernel::resources::current_rss_mb(),
        peak_rss_before_mb,
        peak_rss_after_mb = source_kernel::resources::peak_rss_mb(),
        "Persisted Ceph metadata and source-bound device identity"
    );
    result.map_err(CephMetadataError::from)
}
