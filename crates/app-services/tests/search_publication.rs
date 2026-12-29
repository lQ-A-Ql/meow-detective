#[path = "support/file_search_case.rs"]
mod file_search_case;
#[path = "support/fjall_projection.rs"]
mod fjall_projection;

use app_services::search as publication;
use domain::{evidence_lineage::GenerationRef, DataSourceId};
use persistence_source::runtime::SearchProjectionMarker;
use persistence_source::runtime::SEARCH_PROJECTION_MARKER_SCHEMA_VERSION;
use persistence_source::store::PersistMode;
use persistence_source::test_fixtures::encode_key;
use persistence_source::test_fixtures::KeyPart;
use persistence_source::test_fixtures::KeyspaceName;
use persistence_source::test_fixtures::VersionedEnvelope;

fn setup() -> file_search_case::SearchCase {
    let case = file_search_case::SearchCase::new();
    case.add_source("source", &[file_search_case::document(42)]);
    case
}

fn marker(case: &file_search_case::SearchCase) -> SearchProjectionMarker {
    let source =
        persistence_source::runtime::open_source_read_only(&case.active.case_root, "source")
            .unwrap();
    source
        .search_projection_marker(&source.snapshot(), "source")
        .unwrap()
        .unwrap()
}

fn write_marker(case: &file_search_case::SearchCase, marker: &SearchProjectionMarker) {
    write_envelope(
        case,
        VersionedEnvelope::from_serializable(
            "search_projection_generation",
            SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
            "search:source",
            "source",
            1,
            marker,
        )
        .unwrap(),
    );
}

fn write_envelope(case: &file_search_case::SearchCase, envelope: VersionedEnvelope) {
    let source =
        persistence_source::runtime::open_source_read_write(&case.active.case_root, "source")
            .unwrap();
    source
        .write_envelope(
            KeyspaceName::Meta,
            encode_key("search", &[KeyPart::Text("source".into())]).unwrap(),
            &envelope,
            PersistMode::SyncAll,
        )
        .unwrap();
}

#[test]
fn resolved_publication_keeps_catalog_identity_and_rejects_another_index_session() {
    let case = setup();
    let marker = marker(&case);
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let input = publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .unwrap();
            assert_eq!(input.catalog_generation(), &marker.catalog_generation);
            input
                .validate_index(&marker.generation, marker.schema_version)
                .unwrap();
            assert!(input
                .validate_index("another-index-generation", marker.schema_version)
                .is_err());
            assert!(input
                .validate_index(&marker.generation, marker.schema_version + 1)
                .is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn equal_catalog_counts_do_not_accept_another_catalog_generation() {
    let case = setup();
    let mut marker = marker(&case);
    marker.catalog_generation = GenerationRef::new(
        marker.catalog_generation.source_revision().clone(),
        "different-immutable-catalog",
    )
    .unwrap();
    write_marker(&case, &marker);
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            assert!(publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .is_none());
            Ok(())
        })
        .unwrap();
}

#[test]
fn retained_publication_detects_search_input_changes_without_catalog_count_changes() {
    let case = setup();
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let input = publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .unwrap();
            let control = persistence_source::SourceWriteSession::open_or_create(
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap();
            persistence_source::repositories::SourceMetaRepo::new(&control)
                .bump_revision(persistence_source::repositories::SEARCH_INPUT_REVISION_KEY)
                .unwrap();
            assert!(input.validate().is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn current_marker_corruption_is_reported_by_the_publication_reader() {
    let case = setup();
    write_envelope(
        &case,
        VersionedEnvelope::new(
            "search_projection_generation",
            SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
            "search:source",
            "source",
            1,
            b"{".to_vec(),
        ),
    );
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            assert!(publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .is_err());
            Ok(())
        })
        .unwrap();
}

#[test]
fn previous_marker_version_is_rejected_without_rewriting_the_stored_input() {
    let case = setup();
    let legacy = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        1,
        "search:source",
        "source",
        1,
        &marker(&case),
    )
    .unwrap();
    write_envelope(&case, legacy.clone());
    case.active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            assert!(publication::resolve(
                connection,
                &case.active.case_root,
                &DataSourceId("source".into()),
            )
            .unwrap()
            .is_none());
            let source = persistence_source::runtime::open_source_read_only(
                &case.active.case_root,
                "source",
            )
            .unwrap();
            let stored = source
                .read_envelope(
                    &source.snapshot(),
                    KeyspaceName::Meta,
                    &encode_key("search", &[KeyPart::Text("source".into())]).unwrap(),
                )
                .unwrap()
                .unwrap();
            assert_eq!(stored, legacy);
            Ok(())
        })
        .unwrap();
}

fn search_request_for(source_id: &str) -> domain::file_search::SearchFilesRequest {
    domain::file_search::SearchFilesRequest {
        query: "042".to_string(),
        match_path: true,
        entry_type: domain::file_search::SearchEntryType::File,
        extensions: Vec::new(),
        data_source_ids: vec![source_id.to_string()],
        sort_key: domain::file_search::SearchSortKey::Path,
        sort_direction: domain::file_catalog::FileSortDirection::Asc,
        offset: 0,
        limit: 10,
        cursor: None,
    }
}

fn rebuild_options(
    case: &file_search_case::SearchCase,
    source_id: &str,
) -> import_core::processing::SearchIndexPhaseOptions {
    let source = DataSourceId(source_id.to_string());
    let (scope, db_path, index_dir) = case
        .active
        .with_write(|connection| -> persistence_sqlite::DbResult<_> {
            let (reference, _) =
                persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
                    .current(&case.active.meta.id.0, source_id)?;
            let scope = source_kernel::source_runtime::acquire_published_scope(
                &case.active.case_root,
                &reference,
            )
            .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            let db_path = persistence_source::control::registered_source_db_path(
                connection,
                &case.active.case_root,
                &source,
            )?;
            let index_dir = persistence_source::control::registered_source_index_dir(
                connection,
                &case.active.case_root,
                &source,
            )?;
            Ok((scope, db_path, index_dir))
        })
        .unwrap();
    import_core::processing::SearchIndexPhaseOptions {
        scope,
        publication_lease: None,
        case_root: case.active.case_root.clone(),
        db_path,
        data_source_id: source,
        platform: domain::DataSourcePlatform::Linux,
        index_dir,
        cancel_token: std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
    }
}

#[test]
fn search_index_rebuild_succeeds_while_cached_search_session_holds_previous_generation() {
    let case = setup();
    let old_generation = marker(&case).generation;
    let request = search_request_for("source");
    let before = case
        .active
        .with_read(|connection| {
            app_services::search::search_files_for_case(
                &connection,
                &case.active.case_root,
                &case.active.meta.id,
                &request,
            )
        })
        .unwrap();
    assert_eq!(before.items.len(), 1);

    let options = rebuild_options(&case, "source");
    let rebuilt = import_core::processing::run_search_index_phase_for_mode(
        options,
        import_core::processing::ImportAnalysisMode::MetadataOnly,
    )
    .expect("rebuild must evict cached readers and swap generation cleanly");
    assert_ne!(rebuilt.marker.generation, old_generation);

    let after = case
        .active
        .with_read(|connection| {
            app_services::search::search_files_for_case(
                &connection,
                &case.active.case_root,
                &case.active.meta.id,
                &request,
            )
        })
        .unwrap();
    assert_eq!(after.items.len(), 1);
}

#[test]
fn concurrent_search_queries_and_index_rebuilds_do_not_fail_with_io_error() {
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Arc;

    let case = setup();
    let request = search_request_for("source");
    let stop = Arc::new(AtomicBool::new(false));
    let mut readers = Vec::new();
    for _ in 0..2 {
        let stop = Arc::clone(&stop);
        let root = case.active.case_root.clone();
        let case_id = case.active.meta.id.clone();
        let req = request.clone();
        readers.push(std::thread::spawn(move || {
            let db_path = root.join("app.db");
            let session = persistence_sqlite::CaseReadSession::open(&db_path).unwrap();
            let mut completed = 0usize;
            while !stop.load(Ordering::Acquire) {
                let result =
                    app_services::search::search_files_for_case(&session, &root, &case_id, &req);
                match result {
                    Ok(_) | Err(app_services::search::SearchError::InputChanged) => {
                        completed += 1;
                    }
                    Err(error) => panic!("unexpected concurrent search error: {error:?}"),
                }
            }
            completed
        }));
    }

    for _ in 0..4 {
        let options = rebuild_options(&case, "source");
        import_core::processing::run_search_index_phase_for_mode(
            options,
            import_core::processing::ImportAnalysisMode::MetadataOnly,
        )
        .expect("concurrent rebuild must succeed without IO errors");
    }
    stop.store(true, Ordering::Release);
    for reader in readers {
        assert!(reader.join().unwrap() > 0);
    }
}
