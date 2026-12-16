use super::*;
use crate::tests::support::native_processing::Fixture;
use domain::DataSourcePlatform;
use std::sync::{atomic::AtomicBool, Arc};

#[test]
#[ignore = "S4 generated search page trial; explicit performance runner"]
fn disk_search_trial() {
    let page_size: u64 = std::env::var("FORENSICS_S4_SEARCH_PAGE")
        .unwrap_or_else(|_| "1000".into())
        .parse()
        .unwrap();
    let mut fixture = Fixture::directory(DataSourcePlatform::Windows);
    for index in 0..10000 {
        fixture.write(&format!("report{index:08}.txt"), b"metadata");
    }
    fixture.publish();
    let request = fixture.request(
        crate::native_processing_service::NativeProcessingKind::Search,
        crate::import_analysis::ImportAnalysisMode::MetadataOnly,
    );
    let scope = request.scope;
    let db_path = persistence_source::control::registered_source_db_path(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let index_dir = fixture.case_root.join("search");
    let started = std::time::Instant::now();
    let stats = run_search_index_phase_with_page_size(
        SearchIndexPhaseOptions {
            scope,
            publication_lease: None,
            case_root: fixture.case_root.clone(),
            db_path,
            data_source_id: fixture.source.id.clone(),
            platform: DataSourcePlatform::Windows,
            index_dir: index_dir.clone(),
            cancel_token: Arc::new(AtomicBool::new(false)),
        },
        page_size,
    )
    .unwrap();
    let elapsed = started.elapsed();
    let control = fixture.source_connection();
    let expected_count = persistence_source::repositories::file_repo::FileRepo::new(&control)
        .count_by_data_source(&fixture.source.id)
        .unwrap();
    assert_eq!(stats.indexed_count, expected_count);
    assert_eq!(stats.failed_count, 0);
    let index = SearchIndex::open(&index_dir).unwrap();
    assert_eq!(index.document_count().unwrap(), expected_count);
    let query = search::FileSearchOptions {
        query: "report".into(),
        ..Default::default()
    };
    let session = index.file_query_session(&query).unwrap();
    let hits = session.rank_after(None, 10000).unwrap();
    assert_eq!(hits.total_count, 10000);
    let mut identities = hits
        .hits
        .iter()
        .map(|hit| hit.file_id().to_string())
        .collect::<Vec<_>>();
    identities.sort();
    let mut expected = persistence_source::repositories::file_repo::FileRepo::new(&control)
        .index_page(&fixture.source.id.0, "", 10001)
        .unwrap()
        .into_iter()
        .filter(|entry| entry.is_file())
        .map(|entry| entry.id.0)
        .collect::<Vec<_>>();
    expected.sort();
    assert_eq!(identities, expected);
    use sha2::Digest;
    let digest = hex::encode(sha2::Sha256::digest(identities.join("\n")));
    println!(
        "[s4-search] {}",
        serde_json::json!({"pageSize":page_size,"documents":stats.indexed_count,
            "elapsedNs":elapsed.as_nanos(),"rssMiB":source_kernel::runtime_resources::peak_rss_mb(),"querySha256":digest,
        "visibility":"complete generation published after final commit; metadata-only; no evidence reader"})
    );
}

#[test]
fn catalog_revision_changes_are_detected_on_the_bound_connection() {
    let mut fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.publish();
    let db_path = persistence_source::control::registered_source_db_path(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let writer = persistence_source::SourceWriteSession::open_existing_at_path(&db_path).unwrap();
    let reader = persistence_source::SourceReadSession::open_at_path(&db_path).unwrap();
    let source = fixture.source.id.clone();
    let revision_key =
        persistence_source::repositories::source_meta_repo::SEARCH_INPUT_REVISION_KEY;
    persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&writer)
        .write(revision_key, "0")
        .unwrap();
    assert_eq!(
        persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&reader)
            .read_revision(revision_key)
            .unwrap(),
        0
    );
    let request = fixture.request(
        crate::native_processing_service::NativeProcessingKind::Search,
        crate::import_analysis::ImportAnalysisMode::MetadataOnly,
    );
    let scope = request.scope;
    let projection = MetadataProjection::new(&scope, "0".to_owned()).unwrap();
    persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&writer)
        .bump_revision(revision_key)
        .unwrap();
    assert!(projection.validate(&source, "1").is_err());
}
