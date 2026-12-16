use std::sync::{Arc, Mutex};

use evidence_mount::MountFileHandle;
use persistence_source::instrumentation::ProcessMeasurement;
use persistence_source::store::PartitionRecord;

use crate::mount_service::handle::FilesystemRangeHandle;
use crate::tests::mount_service::registered_case::RegisteredCase;

#[test]
fn raw_filesystem_ranges_validate_the_source_only_at_delivery_boundaries() {
    let image = testing::builders::ext4::minimal_ext4_image();
    let fixture = RegisteredCase::new(&image);
    let scope = evidence_access::source_runtime::media::catalog_scope(
        &fixture.connection,
        fixture.root.path(),
        &fixture.reference,
    )
    .unwrap();
    let partition = PartitionRecord {
        id: "ext4".into(),
        data_source_id: fixture.source.id.0.clone(),
        partition_index: 0,
        name: "ext4".into(),
        kind_label: "Filesystem".into(),
        status: "ready".into(),
        type_guid: None,
        offset: 0,
        length: image.len() as u64,
        filesystem: Some("ext4".into()),
        unlock_hint: None,
        lvm_vg_uuid: None,
        lvm_vg_name: None,
        lvm_lv_uuid: None,
        lvm_lv_name: None,
        lvm_pv_offsets_json: None,
        lvm_pv_sources_json: None,
        gpt_disk_guid: None,
        gpt_partition_uuid: None,
        filesystem_uuid: None,
    };
    let filesystem = super::open_partition_filesystem(
        &scope,
        &fixture.source.source_path,
        &fixture.source.kind,
        &fixture.case.0,
        &partition,
    )
    .unwrap();
    let mut handle = FilesystemRangeHandle::new(
        Arc::new(Mutex::new(filesystem)),
        vec!["test.txt".into()],
        11,
        scope.clone(),
    );
    let validation_reads = {
        let measurement = ProcessMeasurement::start().unwrap();
        scope.validate_cached().unwrap();
        measurement.snapshot().point_reads
    };
    assert!(validation_reads > 0);
    for (offset, length, expected) in [
        (0, 2, b"He".as_slice()),
        (4, 3, b"o W".as_slice()),
        (0, 11, b"Hello World".as_slice()),
    ] {
        let measurement = ProcessMeasurement::start().unwrap();
        assert_eq!(handle.read_at(offset, length).unwrap(), expected);
        assert_eq!(measurement.snapshot().point_reads, 2 * validation_reads);
    }
    fixture.replace_revision();
    assert!(handle.read_at(0, 2).is_err());
}
