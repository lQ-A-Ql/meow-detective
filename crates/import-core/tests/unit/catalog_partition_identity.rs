use std::{sync::atomic::AtomicBool, sync::Arc};

use domain::{DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::repositories::{catalog_file_repo, file_repo::FileRepo};

#[test]
fn candidate_without_preseeded_placeholder_materializes_partition_subtree() {
    let workspace = tempfile::tempdir().unwrap();
    let image = workspace.path().join("volume.raw");
    std::fs::write(&image, testing::builders::ext4::minimal_ext4_image()).unwrap();
    let source = DataSource {
        id: DataSourceId("ds-candidate".into()),
        name: "Partition 4 (EXT4)".into(),
        kind: DataSourceKind::Raw,
        source_path: image.clone(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let connection =
        persistence_source::control::open_source_db(workspace.path(), &source.id).unwrap();
    connection
        .execute(
            "INSERT INTO data_sources
             (id, case_id, name, kind, source_path, imported_at)
             VALUES (?1, 'case-1', ?1, 'raw', ?2, '2026-01-01T00:00:00Z')",
            rusqlite::params![source.id.0, image.to_string_lossy()],
        )
        .unwrap();
    let stats = crate::catalog_build::enumerate_partition(
        &connection,
        &source,
        4,
        &source.name,
        Arc::new(move || {
            fs_ext4::Ext4Reader::open(Box::new(evidence_core::RawImageReader::open(&image)?), 0)
                .map(|reader| Box::new(reader) as Box<dyn evidence_core::FileSystemReader + Send>)
                .map_err(Into::into)
        }),
        0,
        &AtomicBool::new(false),
        None,
    )
    .unwrap();
    assert_eq!(stats.dir_count, 2);
    assert_eq!(stats.file_count, 2);
    let records = FileRepo::new(&connection)
        .find_by_data_source(&source.id)
        .unwrap();
    assert_eq!(records.len(), 4);
    for record in &records {
        assert_eq!(
            catalog_file_repo::partition_index(&connection, &record.id.0).unwrap(),
            Some(4),
        );
    }
    assert!(records.iter().any(|record| record.name == "hello.dat"));
}
