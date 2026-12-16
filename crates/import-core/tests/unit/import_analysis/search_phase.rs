use std::sync::atomic::AtomicBool;
use std::sync::Arc;

use domain::{DataSourcePlatform, EntryType};

use super::{
    insert_file_with_options, seal_source_fixture, setup_source_db, source_scope, workspace,
};
use crate::import_analysis::{run_search_index_phase, SearchIndexPhaseOptions};

#[test]
fn dedicated_search_phase_never_creates_a_missing_source_database() {
    let mut fixture = super::Fixture::directory(DataSourcePlatform::Linux);
    fixture.publish();
    let request = fixture.request(
        super::NativeProcessingKind::Search,
        super::ImportAnalysisMode::MetadataOnly,
    );
    let scope = request.scope;
    let db_path = fixture.case_root.join("missing-source.db");
    let index_dir = fixture.case_root.join("search-index");
    let error = run_search_index_phase(SearchIndexPhaseOptions {
        scope,
        publication_lease: None,
        case_root: fixture.case_root.clone(),
        db_path: db_path.clone(),
        data_source_id: fixture.source.id.clone(),
        platform: DataSourcePlatform::Linux,
        index_dir: index_dir.clone(),
        cancel_token: Arc::new(AtomicBool::new(false)),
    })
    .expect_err("missing source database must fail");

    assert!(
        matches!(
            &error,
            crate::import_analysis::ImportAnalysisError::Persistence(
                persistence_sqlite::DbError::Io(error)
            ) if error.kind() == std::io::ErrorKind::NotFound
        ),
        "{error:?}"
    );
    assert!(error.to_string().contains("not found"));
    assert!(!db_path.exists());
    assert!(!index_dir.exists());
    assert!(!index_dir.with_extension("next").exists());
}

#[test]
fn dedicated_search_phase_indexes_every_metadata_row_without_evidence_reads() {
    let tmp = workspace();
    let (db_path, data_source_id) = setup_source_db(&tmp);
    let connection = persistence_source::SourceWriteSession::open_existing_at_path(&db_path)
        .expect("open source database");
    insert_file_with_options(
        &connection,
        "directory",
        &data_source_id,
        "Downloads/report-data",
        "report-data",
        EntryType::Directory,
        None,
        None,
        false,
    );
    insert_file_with_options(
        &connection,
        "empty",
        &data_source_id,
        "Downloads/report.txt",
        "report.txt",
        EntryType::File,
        Some(0),
        Some("txt"),
        false,
    );
    insert_file_with_options(
        &connection,
        "huge",
        &data_source_id,
        "Downloads/archive.7z",
        "archive.7z",
        EntryType::File,
        Some(3_u64 * 1024 * 1024 * 1024),
        Some("7z"),
        true,
    );
    drop(connection);
    seal_source_fixture(&db_path, &data_source_id);

    let index_dir = tmp.path().join("search-index");
    let stats = run_search_index_phase(SearchIndexPhaseOptions {
        scope: source_scope(tmp.path(), &data_source_id),
        publication_lease: None,
        case_root: tmp.path().to_path_buf(),
        db_path,
        data_source_id,
        platform: DataSourcePlatform::Linux,
        index_dir: index_dir.clone(),
        cancel_token: Arc::new(AtomicBool::new(false)),
    })
    .expect("run metadata search phase");

    assert_eq!(stats.eligible_count, 3);
    assert_eq!(stats.indexed_count, 3);
    assert_eq!(stats.failed_count, 0);
    assert_eq!(stats.skipped_count, 0);
    let index = search::SearchIndex::open(&index_dir).expect("open metadata index");
    assert_eq!(index.document_count().unwrap(), 3);
    let options = search::FileSearchOptions {
        query: "report".to_string(),
        ..Default::default()
    };
    let session = index.file_query_session(&options).unwrap();
    assert_eq!(session.rank_after(None, 10).unwrap().total_count, 2);
}
