use super::{
    search_policy::{mime_hint_for_entry, text_candidate, TextCandidate},
    *,
};
use crate::{
    native_processing_service::{
        execute_native_processing, NativeProcessingError, NativeProcessingKind,
    },
    tests::support::native_processing::{workspace, Fixture},
};
use chrono::{TimeZone, Utc};
use domain::{
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourcePlatform, DataSourceProvenance,
    EntryType, FileEntry, FileEntryId,
};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;
use std::{
    path::PathBuf,
    sync::atomic::{AtomicBool, Ordering},
};
use tempfile::TempDir;

mod raw_fixture;
mod search_phase;

fn setup_source_db(root: &TempDir) -> (PathBuf, DataSourceId) {
    std::fs::create_dir_all(root.path().join("artifacts/objects")).unwrap();
    let case = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&case).unwrap();
    case.execute(
        "INSERT INTO cases(id,name) VALUES('case-1','Native metadata')",
        [],
    )
    .unwrap();
    let source = DataSource {
        id: DataSourceId("ds-1".into()),
        name: "Native metadata".into(),
        kind: DataSourceKind::LogicalDirectory,
        source_path: root.path().join("evidence"),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage =
        persistence_sqlite::repositories::datasource_repo::DataSourceStorage::source_db(
            &source.id.0,
            Some("windows"),
            None,
        );
    storage.import_state = "ready".into();
    DataSourceRepo::new(&case)
        .insert_with_storage(&CaseId("case-1".into()), &source, &storage)
        .unwrap();
    persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
        .bind(
            "case-1",
            &source.id.0,
            &domain::structure::SourceRevisionContent::observed(
                domain::structure::AcquisitionId(source.id.0.clone()),
                0,
                None,
            ),
            false,
        )
        .unwrap();
    let path = root.path().join("sources/ds-1/source.db");
    let control =
        persistence_source::control::opening::open_source_database(&path, &source.id.0).unwrap();
    DataSourceRepo::new(&control)
        .upsert_source_local_metadata(&CaseId("case-1".into()), &source)
        .unwrap();
    (path, source.id)
}

fn seal_source_fixture(path: &std::path::Path, source: &DataSourceId) {
    use persistence_source::store::{
        test_fixtures::{KeyPart, KeyspaceName, VersionedEnvelope},
        PersistMode,
    };
    let control =
        persistence_source::control::opening::open_existing_source_database(path).unwrap();
    let store = persistence_source::runtime::open_store_for_write(&control)
        .unwrap()
        .unwrap();
    let key = persistence_source::store::test_fixtures::encode_key(
        "projection",
        &[KeyPart::Text(source.0.clone())],
    )
    .unwrap();
    let receipt = store
        .write_envelope(
            KeyspaceName::Meta,
            key,
            &VersionedEnvelope::new(
                "source_projection_complete",
                1,
                format!("projection:{}", source.0),
                &source.0,
                1,
                source.0.as_bytes().to_vec(),
            ),
            PersistMode::SyncAll,
        )
        .unwrap();
    persistence_source::store::seal_source_generation_with_control(
        &store,
        &source.0,
        "fixture",
        &hex::encode(receipt.batch_digest),
        &AtomicBool::new(false),
        |_, _| {},
    )
    .unwrap();
    persistence_source::store::pin_verified_immutable_catalog(
        &store,
        &source.0,
        &AtomicBool::new(false),
    )
    .unwrap();
}

fn source_scope(
    root: &std::path::Path,
    source: &DataSourceId,
) -> source_kernel::source_runtime::read_scope::SourceReadScope {
    let case = persistence_sqlite::open_existing_case_read_only(&root.join("app.db")).unwrap();
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .current("case-1", &source.0)
            .unwrap()
            .0;
    source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(root, &reference)
        .unwrap()
}

#[allow(clippy::too_many_arguments)]
fn insert_file_with_options(
    connection: &Connection,
    id: &str,
    source: &DataSourceId,
    path: &str,
    name: &str,
    entry_type: EntryType,
    size: Option<u64>,
    ext: Option<&str>,
    encrypted: bool,
) {
    persistence_source::repositories::file_repo::FileRepo::new(connection)
        .insert_batch(&[FileEntry {
            id: FileEntryId(id.into()),
            parent_id: None,
            data_source_id: source.clone(),
            path: path.into(),
            name: name.into(),
            entry_type,
            size,
            ext: ext.map(str::to_owned),
            deleted: false,
            hidden: false,
            system: false,
            encrypted,
            read_only: false,
            archive: false,
            unix_mode: None,
            created_at: None,
            modified_at: Some(Utc.with_ymd_and_hms(2026, 1, 1, 1, 0, 0).unwrap()),
            accessed_at: None,
            changed_at: None,
            hash_sha256: None,
        }])
        .unwrap();
}

fn insert_file(connection: &Connection, id: &str, source: &DataSourceId, path: &str) {
    insert_file_with_options(
        connection,
        id,
        source,
        path,
        path.rsplit('/').next().unwrap(),
        EntryType::File,
        Some(12),
        Some("txt"),
        false,
    );
}

fn retained_worker(fixture: &Fixture, worker: usize, merged: bool, processed: u64) -> Connection {
    let path = retained_worker_path(fixture, worker);
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    let connection = Connection::open(path).unwrap();
    connection
        .execute_batch(
            "CREATE TABLE index_docs(
                file_id TEXT PRIMARY KEY, path TEXT NOT NULL, text TEXT NOT NULL,
                language TEXT NOT NULL, truncated INTEGER NOT NULL
             );
             CREATE TABLE worker_meta(key TEXT PRIMARY KEY, value TEXT NOT NULL);",
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO index_docs(file_id,path,text,language,truncated)
             VALUES(?1,?1,'retained staging row','unknown',0)",
            [format!("retained-{worker}")],
        )
        .unwrap();
    for (key, value) in [
        ("status", "done".to_owned()),
        ("merged", merged.to_string()),
        ("worker_count", "2".to_owned()),
        ("processed_count", processed.to_string()),
    ] {
        connection
            .execute(
                "INSERT INTO worker_meta(key,value) VALUES(?1,?2)",
                [key, &value],
            )
            .unwrap();
    }
    connection
}

fn retained_worker_path(fixture: &Fixture, worker: usize) -> PathBuf {
    fixture
        .case_root
        .join("staging")
        .join(&fixture.source.id.0)
        .join(format!("analysis_worker_{worker}.db"))
}

fn retained_worker_meta(connection: &Connection, key: &str) -> String {
    connection
        .query_row("SELECT value FROM worker_meta WHERE key=?1", [key], |row| {
            row.get(0)
        })
        .unwrap()
}

fn content_index(fixture: &Fixture) -> search::SearchIndex {
    let metadata = persistence_source::control::registered_source_index_dir(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    search::SearchIndex::open(&persistence_source::control::source_content_index_dir(
        &metadata,
    ))
    .unwrap()
}

#[test]
fn current_index_and_summary_phase_labels_ignore_percent_fallback() {
    for (label, expected) in [
        ("source-index", domain::import::ImportPhase::BuildIndexes),
        (
            "analysis-summary",
            domain::import::ImportPhase::MergeAnalysis,
        ),
    ] {
        let progress = crate::import_pipeline::import_phase_progress_from_profile(
            &domain::JobId("phase-job".into()),
            &CaseId("phase-case".into()),
            None,
            70,
            &format!("phase={label} state=completed elapsedMs=12"),
            false,
        );
        assert_eq!(progress.phase, expected);
        assert_eq!(progress.metrics.elapsed_ms, Some(12));
    }
}

#[test]
fn metadata_only_native_search_indexes_the_actual_empty_catalog_root_without_content_work() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.catalog_records, 1);
    assert_eq!(result.counts.indexed_documents, 1);
    assert_eq!(result.counts.artifact_records, 0);
    assert_eq!(result.counts.timeline_records, 0);
    assert!(result.details.get("content").is_none());
    assert!(result.is_complete());
}

#[test]
fn native_metadata_search_preserves_actual_summary_and_counts() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("a.txt", b"alpha");
    fixture.write("b.txt", b"beta");
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.catalog_records, 3);
    assert_eq!(result.counts.indexed_documents, 3);
    assert_eq!(result.counts.artifact_records, 0);
    assert_eq!(result.counts.timeline_records, 0);
    assert_eq!(
        persistence_source::repositories::timeline_repo::TimelineRepo::new(
            &fixture.source_connection(),
        )
        .count()
        .unwrap(),
        0,
    );
    assert!(result.is_complete());
}

#[test]
fn native_search_cancel_does_not_publish_success_or_mutate_catalog() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("a.txt", b"alpha");
    let catalog = fixture.publish();
    fixture.cancel.store(true, Ordering::Release);
    assert!(matches!(
        fixture.run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly
        ),
        Err(NativeProcessingError::Cancelled),
    ));
    let native = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    assert_eq!(
        native.generation_manifest(&fixture.source.id.0).unwrap(),
        catalog.publication.manifest,
    );
    assert!(native
        .search_projection_marker(&native.snapshot(), &fixture.source.id.0)
        .unwrap()
        .is_none());
}

#[test]
fn done_merged_analysis_worker_dbs_are_left_untouched() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("current.txt", b"current");
    fixture.publish();
    let worker = retained_worker(&fixture, 0, true, 7);
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.indexed_documents, 2);
    assert_eq!(
        worker
            .query_row("SELECT COUNT(*) FROM index_docs", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        1
    );
    assert_eq!(retained_worker_meta(&worker, "merged"), "true");
    assert_eq!(retained_worker_meta(&worker, "processed_count"), "7");
}

#[test]
fn native_search_uses_current_catalog_independently_of_stale_worker_layouts() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("current.txt", b"current");
    fixture.publish();
    let worker0 = retained_worker(&fixture, 0, false, 11);
    let worker1 = retained_worker(&fixture, 1, false, 13);
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.indexed_documents, 2);
    for (worker, count) in [(&worker0, "11"), (&worker1, "13")] {
        assert_eq!(
            worker
                .query_row("SELECT COUNT(*) FROM index_docs", [], |row| row
                    .get::<_, u64>(0))
                .unwrap(),
            1
        );
        assert_eq!(retained_worker_meta(worker, "status"), "done");
        assert_eq!(retained_worker_meta(worker, "worker_count"), "2");
        assert_eq!(retained_worker_meta(worker, "processed_count"), count);
    }
}

#[test]
fn native_search_keeps_unmerged_staging_out_of_published_documents() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("current.txt", b"current");
    fixture.publish();
    let worker = retained_worker(&fixture, 0, false, 5);
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.indexed_documents, 2);
    assert_eq!(
        worker
            .query_row("SELECT COUNT(*) FROM index_docs", [], |row| row
                .get::<_, u64>(0))
            .unwrap(),
        1
    );
    assert_eq!(retained_worker_meta(&worker, "merged"), "false");
    let index = persistence_source::control::registered_source_index_dir(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let index = search::SearchIndex::open(&index).unwrap();
    assert_eq!(index.document_count().unwrap(), 2);
    assert_eq!(
        index
            .file_query_session(&search::FileSearchOptions {
                query: "retained".into(),
                ..Default::default()
            })
            .unwrap()
            .rank_after(None, 10)
            .unwrap()
            .total_count,
        0
    );
}

#[test]
fn native_search_accepts_a_published_non_rbd_source_without_derived_setup() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("ordinary.txt", b"ordinary");
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::BudgetedContent,
        )
        .unwrap();
    assert_eq!(result.source_revision.source_id, fixture.source.id.0);
    assert_eq!(result.details["content"]["indexedCount"], 1);
    assert!(result.is_complete());
}

#[test]
fn content_search_preserves_catalog_metadata_and_publishes_its_exact_index() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("text.txt", b"searchable text");
    fixture.write("binary.bin", &[0, 255, 0, 255]);
    fixture.publish();
    let request = fixture.request(
        NativeProcessingKind::Search,
        ImportAnalysisMode::BudgetedContent,
    );
    let generation = request.scope.generation_ref().unwrap();
    let result = execute_native_processing(request).unwrap();
    let path = persistence_source::control::registered_source_index_dir(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap();
    let index = search::SearchIndex::open(&path).unwrap();
    assert_eq!(
        index.document_count().unwrap(),
        result.counts.indexed_documents
    );
    let native = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    let marker = native
        .search_projection_marker(&native.snapshot(), &fixture.source.id.0)
        .unwrap()
        .unwrap();
    assert_eq!(marker.catalog_generation, generation);
    assert_eq!(marker.generation, index.generation());
    assert_eq!(result.details["generation"], index.generation());
    let content = content_index(&fixture);
    assert_ne!(content.generation(), index.generation());
    assert_eq!(
        result.details["content"]["generation"],
        content.generation()
    );
    assert_eq!(
        content.document_count().unwrap(),
        result.counts.indexed_documents
    );
    assert_eq!(
        content
            .file_query_session(&search::FileSearchOptions {
                query: "searchable".into(),
                ..Default::default()
            })
            .unwrap()
            .rank_after(None, 10)
            .unwrap()
            .total_count,
        1
    );
    assert_eq!(
        index
            .file_query_session(&search::FileSearchOptions {
                query: "binary".into(),
                ..Default::default()
            })
            .unwrap()
            .rank_after(None, 10)
            .unwrap()
            .total_count,
        1
    );
}

#[test]
fn an_unregistered_rbd_revision_is_rejected_before_any_host_reader_is_used() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.publish();
    let request = fixture.request(
        NativeProcessingKind::Search,
        ImportAnalysisMode::BudgetedContent,
    );
    fixture
        .connection
        .execute(
            "UPDATE data_sources SET kind='ceph_rbd' WHERE id=?1",
            [&fixture.source.id.0],
        )
        .unwrap();
    let error = execute_native_processing(request).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("derived source has no public object version"),
        "{error}"
    );
    assert!(!persistence_source::control::registered_source_index_dir(
        &fixture.connection,
        &fixture.case_root,
        &fixture.source.id,
    )
    .unwrap()
    .exists());
}

#[test]
fn native_processing_respects_explicit_worker_settings_and_publishes_real_content() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("a.txt", b"alpha nativeoracle");
    fixture.write("b.txt", b"beta nativeoracle");
    fixture.publish();
    let result = execute_native_processing(fixture.request(
        NativeProcessingKind::Search,
        ImportAnalysisMode::BudgetedContent,
    ))
    .unwrap();
    assert_eq!(result.details["content"]["indexedCount"], 2);
    assert_eq!(result.details["content"]["readCount"], 2);
    assert_eq!(
        content_index(&fixture)
            .search("nativeoracle", 10)
            .unwrap()
            .total_count,
        2
    );
    let mut invalid = fixture.request(
        NativeProcessingKind::Search,
        ImportAnalysisMode::BudgetedContent,
    );
    invalid.max_workers = Some(0);
    assert!(matches!(
        execute_native_processing(invalid),
        Err(NativeProcessingError::InvalidRequest("max_workers")),
    ));
}

#[test]
fn native_analysis_writes_only_its_registered_source() {
    let first = Fixture::directory(DataSourcePlatform::Windows);
    first.write("first.txt", b"firstsourceoracle");
    first.publish();
    let other = Fixture::directory(DataSourcePlatform::Windows);
    other.write("other.txt", b"othersourceoracle");
    let other_catalog = other.publish();
    first
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::BudgetedContent,
        )
        .unwrap();
    assert_eq!(
        content_index(&first)
            .search("firstsourceoracle", 10)
            .unwrap()
            .total_count,
        1
    );
    let native =
        persistence_source::runtime::open_source_read_only(&other.case_root, &other.source.id.0)
            .unwrap();
    assert_eq!(
        native.generation_manifest(&other.source.id.0).unwrap(),
        other_catalog.publication.manifest
    );
    assert!(native
        .search_projection_marker(&native.snapshot(), &other.source.id.0)
        .unwrap()
        .is_none());
}

#[test]
fn typed_file_catalog_entries_reach_the_native_metadata_index() {
    let root = workspace();
    let (database, source) = setup_source_db(&root);
    let control = persistence_sqlite::open_existing_source(&database).unwrap();
    insert_file_with_options(
        &control,
        "f-a",
        &source,
        "a.txt",
        "a.txt",
        EntryType::File,
        Some(5),
        Some("txt"),
        false,
    );
    drop(control);
    seal_source_fixture(&database, &source);
    let stats = run_search_index_phase(SearchIndexPhaseOptions {
        scope: source_scope(root.path(), &source),
        publication_lease: None,
        case_root: root.path().into(),
        db_path: database,
        data_source_id: source,
        platform: DataSourcePlatform::Windows,
        index_dir: root.path().join("index"),
        cancel_token: std::sync::Arc::new(AtomicBool::new(false)),
    })
    .unwrap();
    assert_eq!(stats.eligible_count, 1);
    assert_eq!(stats.indexed_count, 1);
}

#[test]
fn native_catalog_file_feed_uses_a_strict_id_cursor_for_equal_paths() {
    use persistence_source::store::ScanDirection;
    let root = workspace();
    let (database, source) = setup_source_db(&root);
    let control = persistence_sqlite::open_existing_source(&database).unwrap();
    for (id, path) in [
        ("f-b", "same/path.txt"),
        ("f-a", "same/path.txt"),
        ("f-c", "z/path.txt"),
    ] {
        insert_file(&control, id, &source, path);
    }
    drop(control);
    seal_source_fixture(&database, &source);
    let native =
        persistence_source::runtime::open_source_read_only(root.path(), &source.0).unwrap();
    let snapshot = native.snapshot();
    let first = native
        .catalog_list_all(&snapshot, &source.0, None, ScanDirection::Forward, 2)
        .unwrap();
    assert_eq!(
        first
            .records
            .iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        ["f-a", "f-b"]
    );
    let second = native
        .catalog_list_all(
            &snapshot,
            &source.0,
            first.next_cursor.as_deref(),
            ScanDirection::Forward,
            2,
        )
        .unwrap();
    assert_eq!(
        second
            .records
            .iter()
            .map(|record| record.id.as_str())
            .collect::<Vec<_>>(),
        ["f-c"]
    );
    assert!(second.next_cursor.is_none());
}

fn text_entry() -> FileEntry {
    FileEntry {
        id: FileEntryId("small".into()),
        parent_id: None,
        data_source_id: DataSourceId("ds".into()),
        path: "small.txt".into(),
        name: "small.txt".into(),
        entry_type: EntryType::File,
        size: Some(512),
        ext: Some("txt".into()),
        deleted: false,
        hidden: false,
        system: false,
        encrypted: false,
        read_only: false,
        archive: false,
        unix_mode: None,
        created_at: None,
        modified_at: None,
        accessed_at: None,
        changed_at: None,
        hash_sha256: None,
    }
}

#[test]
fn analysis_indexing_skips_large_or_unknown_extension_files() {
    let small = text_entry();
    let large = FileEntry {
        size: Some(infrastructure::constants::IMPORT_TEXT_INDEX_FILE_LIMIT_BYTES + 1),
        ..small.clone()
    };
    let unknown = FileEntry {
        path: "blob.bin".into(),
        name: "blob.bin".into(),
        ext: Some("bin".into()),
        ..small.clone()
    };
    let passwd = FileEntry {
        path: "etc/passwd".into(),
        name: "passwd".into(),
        ext: None,
        ..small.clone()
    };
    assert_eq!(
        text_candidate(&small, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    );
    assert_ne!(
        text_candidate(&large, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    );
    assert_eq!(
        text_candidate(&unknown, DataSourcePlatform::Linux),
        TextCandidate::Sniff
    );
    assert_eq!(
        text_candidate(&passwd, DataSourcePlatform::Linux),
        TextCandidate::KnownText
    );
    assert_ne!(
        text_candidate(&passwd, DataSourcePlatform::Windows),
        TextCandidate::KnownText
    );
}

#[test]
fn analysis_text_policy_supports_server_configs_and_bounded_sniffing() {
    let mut file = text_entry();
    for extension in [
        "sql",
        "cfg",
        "ini",
        "yaml",
        "yml",
        "toml",
        "properties",
        "rb",
        "py",
        "sh",
        "ps1",
        "bat",
        "cmd",
    ] {
        file.ext = Some(extension.into());
        file.name = format!("service.{extension}");
        assert_eq!(
            text_candidate(&file, DataSourcePlatform::Windows),
            TextCandidate::KnownText,
            "{extension}"
        );
    }
    file.ext = Some("dat".into());
    file.name = "config.dat".into();
    file.size = Some(64 * 1024);
    let mime = mime_hint_for_entry(&file, DataSourcePlatform::Windows);
    assert!(search::extract_text_bytes(b"key: value\n".to_vec(), &file.id.0, mime).extractable);
    assert!(!search::extract_text_bytes(vec![0, 1, 2, 0, 4], &file.id.0, mime).extractable);
}

#[test]
fn analysis_text_indexing_raw_exfat_uses_bytes_only_reader() {
    let root = workspace();
    let path = root.path().join("text-exfat.raw");
    raw_fixture::write_exfat_single_file(&path, "LARGE.TXT", &[b'A'; 1536]);
    let fixture = Fixture::raw(&path, DataSourcePlatform::Windows);
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::BudgetedContent,
        )
        .unwrap();
    assert_eq!(result.details["content"]["indexedCount"], 1);
    assert_eq!(result.counts.artifact_records, 0);
    assert_eq!(result.counts.failed_inputs, 0);
    let source = fixture.source_connection();
    let file = persistence_source::repositories::file_repo::FileRepo::new(&source)
        .find_by_data_source(&fixture.source.id)
        .unwrap()
        .into_iter()
        .find(|file| file.name == "LARGE.TXT")
        .unwrap();
    let case = persistence_sqlite::open_existing_case_read_only(&fixture.case_root.join("app.db"))
        .unwrap();
    let reference =
        persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(&case)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
            .0;
    let scope = evidence_access::source_runtime::content::acquire_catalog_scope(
        &case,
        &fixture.case_root,
        &reference,
    )
    .unwrap();
    let mut session =
        evidence_access::file_service::SourceReadSession::open_bound(&fixture.case_root, scope)
            .unwrap();
    let bytes = session
        .with_context(|context| context.read_file_header_by_id(&file.id, 1536))
        .unwrap();
    assert_eq!(bytes, [b'A'; 1536]);
    let entries = persistence_source::repositories::file_repo::FileRepo::new(&source)
        .find_by_data_source(&fixture.source.id)
        .unwrap();
    assert_eq!(
        content_index(&fixture).document_count().unwrap(),
        entries.len() as u64
    );
}

#[test]
fn native_search_uses_bounded_content_reads_for_the_actual_consumer() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    let payload = b"bounded read text";
    fixture.write("payload.txt", payload);
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::BudgetedContent,
        )
        .unwrap();
    assert_eq!(result.details["content"]["readCount"], 1);
    assert_eq!(
        result.details["content"]["admittedBytes"],
        payload.len() as u64
    );
    assert_eq!(result.details["content"]["indexedCount"], 1);
    assert_eq!(result.counts.artifact_records, 0);
}

#[test]
fn metadata_search_keeps_windows_artifact_parsing_in_its_separate_native_component() {
    let root = workspace();
    let path = root.path().join("artifact-exfat.raw");
    let oracle = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/windows-parsers/recycle_v1.bin");
    raw_fixture::write_exfat_single_file(&path, "$IABCDEF", &std::fs::read(oracle).unwrap());
    let fixture = Fixture::raw(&path, DataSourcePlatform::Windows);
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.indexed_documents, 2);
    assert_eq!(result.counts.artifact_records, 0);
    assert!(result.details.get("content").is_none());
    assert!(
        persistence_source::repositories::artifact_repo::ArtifactRepo::new(
            &fixture.source_connection(),
        )
        .list_by_family(None)
        .unwrap()
        .is_empty()
    );
}

#[test]
fn disabled_content_reads_keep_metadata_analysis_independent_of_source_availability() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("missing.txt", b"source bytes");
    fixture.write("other.txt", b"other bytes");
    fixture.publish();
    std::fs::rename(
        &fixture.evidence,
        fixture.evidence.with_extension("unavailable"),
    )
    .unwrap();
    let result = fixture
        .run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert_eq!(result.counts.catalog_records, 3);
    assert_eq!(result.counts.indexed_documents, 3);
    assert_eq!(result.counts.timeline_records, 0);
    assert_eq!(result.counts.artifact_records, 0);
    assert_eq!(result.counts.failed_inputs, 0);
    assert!(result.details.get("content").is_none());
}

#[test]
fn native_analysis_retains_actual_parser_failure_and_independent_success_records() {
    let fixture = Fixture::directory(DataSourcePlatform::Linux);
    fixture.write("var/log/wtmp", &[0xff; 384]);
    fixture.write("home/analyst/.bash_history", b"whoami\n");
    fixture.publish();
    let result = fixture
        .run(
            NativeProcessingKind::Artifacts,
            ImportAnalysisMode::MetadataOnly,
        )
        .unwrap();
    assert!(result.counts.scanned_inputs > 0);
    assert!(result.counts.failed_inputs > 0);
    assert!(!result.is_complete());
    assert!(result
        .diagnostics
        .iter()
        .any(|detail| detail.contains("wtmp parse failed")));
    let records = persistence_source::repositories::artifact_repo::ArtifactRepo::new(
        &fixture.source_connection(),
    )
    .list_by_family(None)
    .unwrap();
    assert!(serde_json::to_string(&records).unwrap().contains("whoami"));
}

#[test]
fn cancelled_native_analysis_keeps_cancellation_and_no_published_search_generation() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("a.txt", b"alpha");
    fixture.publish();
    fixture.cancel.store(true, Ordering::Release);
    assert!(matches!(
        fixture.run(
            NativeProcessingKind::Search,
            ImportAnalysisMode::MetadataOnly
        ),
        Err(NativeProcessingError::Cancelled),
    ));
    let native = persistence_source::runtime::open_source_read_only(
        &fixture.case_root,
        &fixture.source.id.0,
    )
    .unwrap();
    assert!(native
        .search_projection_marker(&native.snapshot(), &fixture.source.id.0)
        .unwrap()
        .is_none());
    assert!(!retained_worker_path(&fixture, 0).exists());
}

#[test]
fn native_startup_failure_preserves_the_source_registration_error() {
    let fixture = Fixture::directory(DataSourcePlatform::Windows);
    fixture.write("evidence.txt", b"registered source bytes");
    fixture.publish();
    let request = fixture.request(
        NativeProcessingKind::Search,
        ImportAnalysisMode::BudgetedContent,
    );
    fixture
        .connection
        .execute(
            "UPDATE data_sources SET schema_version=NULL WHERE id=?1",
            [&fixture.source.id.0],
        )
        .unwrap();
    let error = execute_native_processing(request).unwrap_err();
    assert!(
        error
            .to_string()
            .contains("missing source DB schema version"),
        "{error}"
    );
    assert!(!retained_worker_path(&fixture, 0).exists());
}

#[test]
fn native_metadata_pages_keep_the_page_bound_and_cover_all_published_records() {
    use persistence_source::store::ScanDirection;
    let root = workspace();
    let (database, source) = setup_source_db(&root);
    let control = persistence_sqlite::open_existing_source(&database).unwrap();
    for index in 0..1025 {
        insert_file(
            &control,
            &format!("f-{index:04}"),
            &source,
            &format!("report-{index:04}.txt"),
        );
    }
    drop(control);
    seal_source_fixture(&database, &source);
    let native =
        persistence_source::runtime::open_source_read_only(root.path(), &source.0).unwrap();
    let snapshot = native.snapshot();
    let mut cursor = None;
    let mut ids = Vec::new();
    loop {
        let page = native
            .catalog_list_all(
                &snapshot,
                &source.0,
                cursor.as_deref(),
                ScanDirection::Forward,
                256,
            )
            .unwrap();
        assert!(page.records.len() <= 256);
        ids.extend(page.records.into_iter().map(|record| record.id));
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    assert_eq!(
        ids,
        (0..1025)
            .map(|index| format!("f-{index:04}"))
            .collect::<Vec<_>>()
    );
}
