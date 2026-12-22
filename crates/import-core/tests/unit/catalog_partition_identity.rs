use std::{sync::atomic::AtomicBool, sync::Arc};

use domain::{CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance};
use persistence_source::repositories as catalog_file_repo;
use persistence_source::repositories::DataSourceRepo;
use persistence_source::repositories::FileRepo;

#[test]
fn candidate_without_preseeded_placeholder_materializes_partition_subtree() {
    let workspace = tempfile::tempdir().unwrap();
    let image = workspace.path().join("volume.raw");
    std::fs::write(&image, testing::builders::minimal_ext4_image()).unwrap();
    let source = DataSource {
        id: DataSourceId("ds-candidate".into()),
        name: "Partition 4 (EXT4)".into(),
        kind: DataSourceKind::Raw,
        source_path: image.clone(),
        imported_at: chrono::Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut connection =
        persistence_source::control::open_source_db(workspace.path(), &source.id).unwrap();
    persistence_source::control::bind_generation(&connection, "source.fjall.build.candidate")
        .unwrap();
    connection
        .with_immediate_tx(|transaction| {
            DataSourceRepo::new(transaction)
                .upsert_source_local_metadata(&CaseId("case-1".into()), &source)
        })
        .unwrap();
    let stats = evidence_access::datasource_service::enumerate_partition(
        &mut connection,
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
