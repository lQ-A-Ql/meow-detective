use crate::staging::{PartitionEntry, PartitionStatus};
use domain::error::{ErrorCategory, ServiceErrorCategory};
use evidence_access::datasource_service::{
    ImageFilesystemProbe, ImageFilesystemSource, UnsupportedImageKind, UnsupportedImageVolume,
};
use persistence_source::staging::{EnumerationCounts, StagingRepo};

#[test]
fn a_missing_checkpoint_requeues_a_completed_generic_partition() {
    let root = tempfile::tempdir().unwrap();
    let mut manifest = crate::tests::staging_support::single_done_manifest("missing", "FAT");
    super::refresh_partition_statuses(root.path(), "missing", &mut manifest).unwrap();
    assert_eq!(manifest.partitions[0].status, PartitionStatus::Pending);
    assert!(!crate::staging::staging_db_path(root.path(), "missing", 0).exists());
}

#[test]
fn refresh_restores_all_partition_counters_before_saving_manifest() {
    let root = tempfile::tempdir().unwrap();
    let mut manifest = crate::staging::StagingManifest::create("resume-source", "test.raw", "raw");
    manifest.partitions.push(PartitionEntry {
        index: 1,
        name: "partition".into(),
        fs_kind: "ntfs".into(),
        output: crate::staging::PartitionOutput::Staged,
        status: PartitionStatus::Pending,
        file_count: 0,
        dir_count: 0,
        total_size: 0,
        last_path: None,
        completed_at: None,
        error: Some("stale failure".into()),
    });
    let mut session =
        crate::staging::open_partition_staging(root.path(), "resume-source", 1).unwrap();
    StagingRepo::complete_enum(
        &mut session,
        EnumerationCounts {
            file_count: 13,
            dir_count: 4,
            total_size: 123_456,
        },
    )
    .unwrap();
    drop(session);
    super::refresh_partition_statuses(root.path(), "resume-source", &mut manifest).unwrap();
    let persisted = crate::staging::StagingManifest::load(root.path(), "resume-source")
        .unwrap()
        .unwrap();
    let partition = &persisted.partitions[0];
    assert_eq!(partition.status, PartitionStatus::Done);
    assert_eq!(
        (
            partition.file_count,
            partition.dir_count,
            partition.total_size
        ),
        (13, 4, 123_456)
    );
    assert!(partition.error.is_none());
}

fn bluestore_volume(name: &str) -> UnsupportedImageVolume {
    UnsupportedImageVolume {
        kind: UnsupportedImageKind::CephBlueStore,
        source: ImageFilesystemSource::LvmLogicalVolume,
        name: Some(name.to_string()),
        size_bytes: Some(4096),
        lvm_identity: None,
    }
}

#[test]
fn single_bluestore_volume_is_supported_by_metadata_path() {
    let probe = ImageFilesystemProbe {
        gpt_disk_guid: None,
        candidates: Vec::new(),
        partitions: Vec::new(),
        unsupported_volumes: vec![bluestore_volume("osd-block-0")],
        warnings: Vec::new(),
    };

    assert!(super::reject_multiple_bluestore_volumes(&probe).is_ok());
}

#[test]
fn multiple_bluestore_volumes_fail_closed_with_typed_error() {
    let probe = ImageFilesystemProbe {
        gpt_disk_guid: None,
        candidates: Vec::new(),
        partitions: Vec::new(),
        unsupported_volumes: vec![
            bluestore_volume("osd-block-0"),
            bluestore_volume("osd-block-1"),
        ],
        warnings: Vec::new(),
    };

    let error = super::reject_multiple_bluestore_volumes(&probe).unwrap_err();
    assert_eq!(error.code(), Some("CEPH_BLUESTORE_LAYOUT_UNSUPPORTED"));
    assert_eq!(error.category(), ErrorCategory::Unsupported);
    let details = error
        .safe_details()
        .expect("typed error should expose safe details");
    assert_eq!(details["volumeCount"], serde_json::Value::from(2_u64));
}

#[test]
fn lvm_pool_placeholder_is_metadata_ready_without_claiming_a_readable_filesystem() {
    use evidence_access::datasource_service::{
        ImageFilesystemKind, PartitionRecord, PartitionStatus,
    };

    let mut partition = PartitionRecord {
        index: 3,
        name: "LVM PV".into(),
        kind_label: "LVM".into(),
        type_guid: None,
        gpt_partition_uuid: None,
        filesystem_uuid: None,
        offset: 0,
        length: 4096,
        status: PartitionStatus::Supported,
        filesystem: Some(ImageFilesystemKind::LvmPool),
        lvm_identity: None,
    };
    assert_eq!(super::partition_status_label(&partition), "ready_metadata");
    partition.status = PartitionStatus::Expanded;
    assert_eq!(super::partition_status_label(&partition), "redirected");
    partition.status = PartitionStatus::Supported;
    partition.filesystem = Some(ImageFilesystemKind::Fat);
    assert_eq!(super::partition_status_label(&partition), "queued");
}
