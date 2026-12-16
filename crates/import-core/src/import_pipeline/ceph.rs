use std::collections::BTreeMap;
use std::io::SeekFrom;
use std::sync::atomic::AtomicBool;

use ceph_reconstruction::import_pipeline::build_bluefs_aggregate;
use ceph_reconstruction::import_pipeline::build_device_binding;
use ceph_reconstruction::import_pipeline::build_omap_aggregate;
use ceph_reconstruction::import_pipeline::inventory_rocksdb_manifest;
use ceph_reconstruction::import_pipeline::replay_bluefs_log;
use ceph_reconstruction::import_pipeline::BluefsExtentReader;
use ceph_reconstruction::import_pipeline::CephMetadataError;
use ceph_wire::{
    decode_bdev_label_block, decode_bluefs_super_block, select_bdev_label, BdevLabel, BluefsSuper,
    BDEV_LABEL_BLOCK_SIZE, BDEV_LABEL_POSITIONS, BLUEFS_SUPER_BLOCK_SIZE, BLUEFS_SUPER_OFFSET,
};
use persistence_source::repositories::CephOsdInventoryRecord;
use persistence_source::repositories::CephOsdLabelReplicaRecord;
use persistence_source::repositories::CephOsdRepo;

use evidence_access::datasource_service::{
    ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemProbe, UnsupportedImageKind,
    UnsupportedImageVolume,
};

use super::ceph_metadata_audit::{audit_bluefs_inventory, CephMetadataAggregate};
use super::context::ImportJobContext;
use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;

const BLUEFS_RESERVED_BYTES: u64 = BLUEFS_SUPER_OFFSET + BLUEFS_SUPER_BLOCK_SIZE as u64;
const BLUEFS_SINGLE_SHARED_BDEV: u32 = 1;

pub(crate) fn persist_bluestore_probe(
    ctx: &ImportJobContext<'_>,
    data_source: &domain::DataSource,
    probe: &ImageFilesystemProbe,
) -> Result<(), CatalogBuildError> {
    let volume = bluestore_volume(probe)?;
    let mut reader = open_bluestore_reader(ctx, volume)?;
    let replicas = read_label_replicas(&mut *reader, volume.size_bytes)?;
    if replicas.iter().any(|replica| {
        replica.label.size == 0
            || volume
                .size_bytes
                .is_some_and(|size| replica.label.size > size)
    }) {
        return Err(CephMetadataError::invalid_metadata(
            "BlueStore label reports a device size outside the mapped logical volume",
        )
        .into());
    }
    let requested_uuid = replicas
        .iter()
        .find(|replica| replica.position == 0)
        .map(|replica| replica.label.osd_uuid);
    let selection = select_bdev_label(
        replicas
            .iter()
            .map(|replica| (replica.position, replica.label.clone())),
        requested_uuid,
    )
    .map_err(CephMetadataError::from)?;
    let matching_replica_count = replicas
        .iter()
        .filter(|replica| replica.label.osd_uuid == selection.label.osd_uuid)
        .count();
    let inventory_id = format!("ceph-osd:{}", selection.label.osd_uuid);
    let key_present = selection.label.metadata.contains_key("osd_key");
    let sanitized_metadata = sanitized_metadata(&selection.label.metadata, key_present);
    let label_health = label_health(&replicas, &selection);
    let inventory = inventory_record(
        data_source,
        volume,
        &InventoryBuild {
            inventory_id: &inventory_id,
            selection: &selection,
            metadata: &sanitized_metadata,
            osd_key_present: key_present,
            replica_count: matching_replica_count,
            label_health,
        },
    )?;
    let replica_records = replica_records(
        &inventory_id,
        &replicas,
        selection.label.osd_uuid,
        &selection.valid_positions,
    );
    let device_binding = build_device_binding(data_source, volume, &inventory)?;
    let metadata = inventory
        .bluefs_enabled
        .is_some_and(|enabled| enabled)
        .then(|| {
            read_bluefs_inventory(
                &mut *reader,
                data_source,
                ctx.case_root,
                &inventory_id,
                selection.label.osd_uuid,
                selection.label.size,
                ctx.options.cancel_token.as_ref(),
            )
        })
        .transpose()?;
    let repo = CephOsdRepo::new(ctx.source_connection()?);
    if ctx.cancel_requested() {
        return Err(CatalogBuildError::Cancelled);
    }
    super::ceph_persistence::persist_probe_records(
        &repo,
        &data_source.id.0,
        &inventory,
        &replica_records,
        &device_binding,
        metadata.as_ref(),
    )?;
    if let Some(records) = &metadata {
        audit_bluefs_inventory(ctx, data_source, records);
    }
    Ok(())
}

fn bluestore_volume(
    probe: &ImageFilesystemProbe,
) -> Result<&UnsupportedImageVolume, CephMetadataError> {
    probe
        .unsupported_volumes
        .iter()
        .find(|volume| volume.kind == UnsupportedImageKind::CephBlueStore)
        .ok_or_else(|| {
            CephMetadataError::invalid_metadata("BlueStore probe did not retain a device identity")
        })
}

fn open_bluestore_reader(
    ctx: &ImportJobContext<'_>,
    volume: &UnsupportedImageVolume,
) -> Result<Box<dyn evidence_core::EvidenceReader>, CatalogBuildError> {
    let candidate = ImageFilesystemCandidate {
        partition_index: None,
        partition_name: volume.name.clone(),
        kind: ImageFilesystemKind::LvmPool,
        offset: 0,
        length: volume.size_bytes,
        source: volume.source,
        lvm_identity: volume.lvm_identity.clone(),
    };
    if let Some(plan) = &ctx.import_config.collection_plan {
        let scope = ctx.runtime.as_ref().and_then(|runtime| {
            runtime
                .factory(ctx.options.cancel_token, ctx.options.deadline_unix_ms)
                .reader_scope()
        });
        if let Some(identity) = &candidate.lvm_identity {
            return plan
                .open_verified_lvm_reader(identity, scope, ctx.options.cancel_token)
                .map_err(CatalogBuildError::from);
        }
        let runtime = ctx
            .runtime
            .as_ref()
            .ok_or(CatalogBuildError::SourceRuntimeMissing)?;
        return runtime
            .open_reader_with_cancel(ctx.options.cancel_token, ctx.options.deadline_unix_ms)
            .map_err(CatalogBuildError::from);
    }
    if let Some(runtime) = &ctx.runtime {
        if candidate.lvm_identity.is_some() {
            return evidence_core::EvidenceReaderFactory::open_reader_with_cancel(
                &crate::native_catalog_service::SourceLocalLvmFactory::new(
                    &ctx.import_config.source_path,
                    runtime.factory(ctx.options.cancel_token, ctx.options.deadline_unix_ms),
                    &candidate,
                )
                .map_err(CatalogBuildError::from)?,
                ctx.options.cancel_token,
            )
            .map_err(CatalogBuildError::from);
        }
        return runtime
            .open_reader_with_cancel(ctx.options.cancel_token, ctx.options.deadline_unix_ms)
            .map_err(CatalogBuildError::from);
    }
    evidence_access::file_service::open_image_candidate(
        &ctx.import_config.source_path,
        &ctx.import_config.kind,
        &candidate,
    )
    .map(|(reader, _)| reader)
    .map_err(CatalogBuildError::from)
}

#[derive(Debug)]
struct LabelReplica {
    position: u64,
    label: BdevLabel,
}

fn read_label_replicas(
    reader: &mut dyn evidence_core::EvidenceReader,
    known_size: Option<u64>,
) -> Result<Vec<LabelReplica>, CephMetadataError> {
    let device_size = known_size.unwrap_or_else(|| reader.info().size);
    let mut replicas = Vec::new();
    for position in BDEV_LABEL_POSITIONS {
        if position.saturating_add(BDEV_LABEL_BLOCK_SIZE as u64) > device_size {
            continue;
        }
        reader
            .seek(SeekFrom::Start(position))
            .map_err(CephMetadataError::from)?;
        let mut block = vec![0; BDEV_LABEL_BLOCK_SIZE];
        reader
            .read_exact(&mut block)
            .map_err(CephMetadataError::from)?;
        if let Ok(label) = decode_bdev_label_block(&block) {
            replicas.push(LabelReplica { position, label });
        }
    }
    if replicas.is_empty() {
        return Err(CephMetadataError::invalid_metadata(
            "BlueStore signature was detected but no complete CRC-valid label could be decoded",
        ));
    }
    Ok(replicas)
}

fn read_bluefs_inventory(
    reader: &mut dyn evidence_core::EvidenceReader,
    data_source: &domain::DataSource,
    case_root: &std::path::Path,
    inventory_id: &str,
    expected_osd_uuid: uuid::Uuid,
    device_size: u64,
    cancel_token: &AtomicBool,
) -> Result<CephMetadataAggregate, CephMetadataError> {
    let block_end = BLUEFS_SUPER_OFFSET
        .checked_add(BLUEFS_SUPER_BLOCK_SIZE as u64)
        .ok_or_else(|| CephMetadataError::invalid_metadata("BlueFS superblock offset overflow"))?;
    if block_end > device_size {
        return Err(CephMetadataError::invalid_metadata(
            "BlueFS superblock lies outside the selected BlueStore device",
        ));
    }
    reader
        .seek(SeekFrom::Start(BLUEFS_SUPER_OFFSET))
        .map_err(CephMetadataError::from)?;
    let mut block = vec![0; BLUEFS_SUPER_BLOCK_SIZE];
    reader
        .read_exact(&mut block)
        .map_err(CephMetadataError::from)?;
    let superblock = decode_bluefs_super_block(&block)?;
    if superblock.osd_uuid != expected_osd_uuid {
        return Err(CephMetadataError::invalid_metadata(format!(
            "BlueFS OSD UUID {} does not match BlueStore label UUID {}",
            superblock.osd_uuid, expected_osd_uuid
        )));
    }
    validate_bluefs_extents(&superblock, device_size)?;
    let mut extent_reader = BluefsExtentReader::new(
        reader,
        BLUEFS_SINGLE_SHARED_BDEV as u8,
        device_size,
        BLUEFS_RESERVED_BYTES,
    );
    let replay = replay_bluefs_log(&mut extent_reader, &superblock)?;
    let rocksdb = inventory_rocksdb_manifest(
        &mut extent_reader,
        &replay,
        case_root,
        &data_source.id.0,
        inventory_id,
        device_size,
        cancel_token,
    )?;
    let bluefs = build_bluefs_aggregate(&data_source.id.0, inventory_id, superblock, replay);
    let omap = build_omap_aggregate(&data_source.id.0, &rocksdb.semantic, &rocksdb.omap)?;
    Ok(CephMetadataAggregate {
        bluefs,
        rocksdb: rocksdb.manifest,
        ssts: rocksdb.ssts,
        wals: rocksdb.wals,
        latest_state: rocksdb.latest_state,
        semantic: rocksdb.semantic,
        omap,
    })
}

fn validate_bluefs_extents(
    superblock: &BluefsSuper,
    device_size: u64,
) -> Result<(), CephMetadataError> {
    let layout = superblock.memorized_layout.as_ref().ok_or_else(|| {
        CephMetadataError::invalid_metadata(
            "BlueFS superblock has no memorized device layout; extent ownership is ambiguous",
        )
    })?;
    if layout.dedicated_db || layout.dedicated_wal {
        return Err(CephMetadataError::unsupported_feature(
            "BlueFS dedicated DB/WAL devices are outside the Stage 2 single-device boundary",
        ));
    }
    if layout.shared_bdev != BLUEFS_SINGLE_SHARED_BDEV {
        return Err(CephMetadataError::unsupported_feature(format!(
            "BlueFS single-device layout references unsupported shared device {}",
            layout.shared_bdev
        )));
    }
    for extent in &superblock.log_fnode.extents {
        if u32::from(extent.bdev) != layout.shared_bdev {
            return Err(CephMetadataError::invalid_metadata(format!(
                "BlueFS log extent references unbound device {} instead of shared device {}",
                extent.bdev, layout.shared_bdev
            )));
        }
        let end = extent
            .offset
            .checked_add(u64::from(extent.length))
            .ok_or_else(|| CephMetadataError::invalid_metadata("BlueFS log extent end overflow"))?;
        if extent.offset < BLUEFS_RESERVED_BYTES {
            return Err(CephMetadataError::invalid_metadata(format!(
                "BlueFS log extent starts inside the reserved label/superblock region at {}",
                extent.offset
            )));
        }
        if end > device_size {
            return Err(CephMetadataError::invalid_metadata(format!(
                "BlueFS log extent end {end} exceeds device size {device_size}"
            )));
        }
        if extent.offset % u64::from(superblock.block_size) != 0
            || extent.length % superblock.block_size != 0
        {
            return Err(CephMetadataError::invalid_metadata(
                "BlueFS log extent is not aligned to the superblock block size",
            ));
        }
    }
    Ok(())
}

fn inventory_record(
    data_source: &domain::DataSource,
    volume: &UnsupportedImageVolume,
    build: &InventoryBuild<'_>,
) -> Result<CephOsdInventoryRecord, CatalogBuildError> {
    let identity = volume.lvm_identity.as_ref();
    Ok(CephOsdInventoryRecord {
        id: build.inventory_id.to_string(),
        data_source_id: data_source.id.0.clone(),
        partition_index: None,
        lvm_vg_uuid: identity.map(|value| value.vg_uuid.clone()),
        lvm_vg_name: identity.map(|value| value.vg_name.clone()),
        lvm_lv_uuid: identity.map(|value| value.lv_uuid.clone()),
        lvm_lv_name: identity.map(|value| value.lv_name.clone()),
        osd_uuid: build.selection.label.osd_uuid.to_string(),
        ceph_fsid: build.metadata.get("ceph_fsid").cloned(),
        whoami: parse_optional(build.metadata, "whoami")?,
        device_role: build
            .metadata
            .get("type")
            .cloned()
            .unwrap_or_else(|| "bluestore".to_string()),
        device_size: build.selection.label.size,
        birth_time_seconds: i64::from(build.selection.label.birth_time.seconds),
        birth_time_nanoseconds: build.selection.label.birth_time.nanoseconds,
        description: build.selection.label.description.clone(),
        is_multi: build.selection.is_multi,
        selected_epoch: build.selection.epoch,
        valid_label_count: build.replica_count as u32,
        label_health: build.label_health.clone(),
        osd_key_present: build.osd_key_present,
        kv_backend: build.metadata.get("kv_backend").cloned(),
        bluefs_enabled: parse_bool(build.metadata.get("bluefs"))?,
        ceph_version_when_created: build.metadata.get("ceph_version_when_created").cloned(),
        require_osd_release: parse_optional(build.metadata, "require_osd_release")?,
        sanitized_metadata_json: serde_json::to_string(build.metadata)?,
    })
}

struct InventoryBuild<'a> {
    inventory_id: &'a str,
    selection: &'a ceph_wire::BdevLabelSelection,
    metadata: &'a BTreeMap<String, String>,
    osd_key_present: bool,
    replica_count: usize,
    label_health: String,
}

fn replica_records(
    inventory_id: &str,
    replicas: &[LabelReplica],
    osd_uuid: uuid::Uuid,
    selected_positions: &[u64],
) -> Vec<CephOsdLabelReplicaRecord> {
    replicas
        .iter()
        .filter(|replica| replica.label.osd_uuid == osd_uuid)
        .map(|replica| CephOsdLabelReplicaRecord {
            inventory_id: inventory_id.to_string(),
            position: replica.position,
            device_size: replica.label.size,
            birth_time_seconds: i64::from(replica.label.birth_time.seconds),
            birth_time_nanoseconds: replica.label.birth_time.nanoseconds,
            description: replica.label.description.clone(),
            is_multi: replica.label.is_multi(),
            epoch: replica.label.epoch().ok().flatten(),
            is_selected: selected_positions.contains(&replica.position),
            struct_version: replica.label.struct_version,
            struct_compat_version: replica.label.struct_compat_version,
        })
        .collect()
}

fn sanitized_metadata(
    metadata: &BTreeMap<String, String>,
    osd_key_present: bool,
) -> BTreeMap<String, String> {
    const ALLOWED_KEYS: &[&str] = &[
        "bluefs",
        "ceph_fsid",
        "ceph_version_when_created",
        "created_at",
        "epoch",
        "kv_backend",
        "magic",
        "mkfs_done",
        "multi",
        "ready",
        "require_osd_release",
        "type",
        "whoami",
    ];
    let mut sanitized = metadata
        .iter()
        .filter(|(key, _)| ALLOWED_KEYS.contains(&key.as_str()))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect::<BTreeMap<_, _>>();
    sanitized.insert("osd_key_present".to_string(), osd_key_present.to_string());
    sanitized
}

fn label_health(replicas: &[LabelReplica], selection: &ceph_wire::BdevLabelSelection) -> String {
    let matching = replicas
        .iter()
        .filter(|replica| replica.label.osd_uuid == selection.label.osd_uuid)
        .count();
    if selection.valid_positions.len() == matching && matching > 1 {
        "healthy".to_string()
    } else if matching > 1 {
        "staleReplica".to_string()
    } else {
        "singleReplica".to_string()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/import_pipeline/ceph.rs"]
mod tests;

fn parse_optional<T>(
    metadata: &BTreeMap<String, String>,
    key: &'static str,
) -> Result<Option<T>, CephMetadataError>
where
    T: std::str::FromStr,
    T::Err: std::fmt::Display,
{
    metadata
        .get(key)
        .map(|value| {
            value.parse().map_err(|error| {
                CephMetadataError::invalid_metadata(format!(
                    "invalid BlueStore metadata field {key}: {error}"
                ))
            })
        })
        .transpose()
}

fn parse_bool(value: Option<&String>) -> Result<Option<bool>, CephMetadataError> {
    value
        .map(|value| match value.as_str() {
            "1" | "true" | "yes" => Ok(true),
            "0" | "false" | "no" => Ok(false),
            _ => Err(CephMetadataError::invalid_metadata(format!(
                "invalid BlueStore boolean metadata value: {value}"
            ))),
        })
        .transpose()
}
