use super::*;
use crate::file_service::PreviewPartitionCandidate;

fn descriptor(path: &Path) -> PreviewDescriptor {
    PreviewDescriptor {
        case_id: "preview-errors".into(),
        file_id: "mft:0:6".into(),
        source_kind: "raw".into(),
        source_path: path.to_string_lossy().into_owned(),
        partition_index: Some(0),
        filesystem_kind: Some("NTFS".into()),
        path: "[P0]/file.bin".into(),
        mime: None,
        size: 10,
        data_source_id: "source".into(),
        partition_candidates: vec![PreviewPartitionCandidate {
            partition_index: 0,
            filesystem_kind: "NTFS".into(),
            offset: 0,
            lvm_identity: None,
        }],
        entry_size: 10,
        entry_modified_at: None,
        ceph_fs: None,
    }
}

#[test]
fn native_preview_preparation_propagates_invalid_filesystem_and_partition() {
    let root = tempfile::tempdir().unwrap();
    let image = root.path().join("invalid.raw");
    std::fs::write(&image, [0; 8192]).unwrap();
    let connection = rusqlite::Connection::open_in_memory().unwrap();
    let mut descriptor = descriptor(&image);
    let prepare = |descriptor: &PreviewDescriptor| {
        prepare_native_filesystem_file(
            &connection,
            &connection,
            root.path(),
            &CaseId("preview-errors".into()),
            &DataSourceId("source".into()),
            descriptor,
        )
    };
    assert!(prepare(&descriptor).is_err());
    descriptor.partition_candidates.clear();
    assert!(prepare(&descriptor).is_err());
    descriptor.source_kind = "logical_directory".into();
    assert!(prepare(&descriptor).unwrap().is_none());
}
