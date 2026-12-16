use super::*;
use crate::file_service::PreviewPartitionCandidate;
use domain::DataSourceId;

use crate::tests::registered_source as fixture;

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
            filesystem_kind: crate::datasource_service::ImageFilesystemKind::Ntfs,
            length: None,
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
    let fixture = fixture::Fixture::new();
    let reference = fixture.source("source", &[0; 8192], &[]);
    let image = fixture.path("source");
    let read_scope = source_kernel::source_runtime::read_scope::SourceReadScope::acquire(
        fixture.root.path(),
        &reference,
    )
    .unwrap();
    let source = persistence_source::SourceReadSession::open_registered(
        &fixture.conn,
        fixture.root.path(),
        &DataSourceId("source".into()),
    )
    .unwrap();
    let mut descriptor = descriptor(&image);
    let prepare = |descriptor: &PreviewDescriptor| {
        let opened = OpenedPreview {
            global_id: GlobalFileId::new(
                DataSourceId("source".into()),
                domain::FileEntryId(descriptor.file_id.clone()),
            ),
            descriptor: descriptor.clone(),
            detected: None,
            effective_mime: None,
            global_file_id: "ds:source:mft:0:6".into(),
            read_scope: read_scope.clone(),
        };
        prepare_native_filesystem_file(&source, &fixture.conn, fixture.root.path(), &opened)
    };
    assert!(prepare(&descriptor).is_err());
    descriptor.partition_candidates.clear();
    assert!(prepare(&descriptor).is_err());
    descriptor.source_kind = "logical_directory".into();
    assert!(prepare(&descriptor).unwrap().is_none());
}
