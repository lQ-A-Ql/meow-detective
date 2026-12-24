#[path = "support/evidence_case.rs"]
mod fixture;
use app_services::search as content_index_service;
use app_services::search as search_service;
use domain::file_search::SearchFilesRequest;
use domain::{Artifact, ArtifactId, EntryType, FileEntryId};
use persistence_source::repositories::ArtifactRepo;
use std::sync::atomic::{AtomicBool, Ordering};
fn setup() -> fixture::EvidenceCase {
    let case = fixture::EvidenceCase::new();
    let evidence = case.temp.path().join("content-source");
    std::fs::create_dir(&evidence).unwrap();
    let utf16 = [0xff, 0xfe]
        .into_iter()
        .chain(
            "phrase beyond preview"
                .encode_utf16()
                .flat_map(u16::to_le_bytes),
        )
        .collect::<Vec<_>>();
    let text = format!("{} distinctive token", "prefix ".repeat(200));
    let files = [
        ("a", "named.txt", text.into_bytes()),
        ("b", "binary.txt", vec![0; 100]),
        ("c", "large.txt", vec![b'x'; 1024 * 1024 + 1]),
        ("d", "encoding.bin", vec![0xff, 0x80, 0x81]),
        ("e", "utf16.bin", utf16),
    ];
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let source = case.building_source(
                conn,
                "source",
                &evidence,
                domain::DataSourceKind::LogicalDirectory,
            );
            for (id, path, bytes) in files {
                std::fs::write(evidence.join(path), &bytes).unwrap();
                fixture::entry_with_metadata(
                    &source,
                    "source",
                    id,
                    path,
                    bytes.len() as u64,
                    EntryType::File,
                    None,
                );
            }
            fixture::entry_with_metadata(
                &source,
                "source",
                "f",
                "missing.txt",
                20,
                EntryType::File,
                None,
            );
            fixture::entry_with_metadata(
                &source,
                "source",
                "g",
                "empty",
                0,
                EntryType::Directory,
                None,
            );
            fixture::publish_source(&source, "source");
            ArtifactRepo::new(&source)
                .insert_batch(
                    &[Artifact {
                        id: ArtifactId("artifact".into()),
                        family: "test".into(),
                        title: "artifactonly".into(),
                        summary: "structured annotation".into(),
                        source_object_id: Some(FileEntryId("a".into())),
                        extractor_id: Some("test".into()),
                        extractor_version: None,
                        confidence: None,
                        source_attribution: None,
                        created_at: chrono::Utc::now(),
                        attrs: Default::default(),
                    }],
                    &case.active.meta.id.0,
                    "source",
                )
                .unwrap();
            let index = search::SearchIndex::create(
                &persistence_source::control::registered_source_index_dir(
                    conn,
                    &case.active.case_root,
                    &domain::DataSourceId("source".into()),
                )
                .unwrap(),
            )
            .unwrap();
            let mut writer = index.metadata_writer().unwrap();
            writer
                .add_documents(&[search::SearchFileDocument {
                    file_id: "a".into(),
                    path: "named.txt".into(),
                    name: "named.txt".into(),
                    extension: "txt".into(),
                    entry_type: "file".into(),
                    size: Some(1),
                    modified_at: None,
                    deleted: false,
                    hidden: false,
                    system: false,
                    encrypted: false,
                }])
                .unwrap();
            writer.commit().unwrap();
            let reference = persistence_sqlite::repositories::SourceRevisionRepo::new(conn)
                .current(&case.active.meta.id.0, "source")
                .unwrap()
                .0;
            let scope = source_kernel::source_runtime::acquire_published_scope(
                &case.active.case_root,
                &reference,
            )
            .unwrap();
            import_core::projections::publish_generation(
                &source,
                &scope,
                &persistence_source::control::registered_source_index_dir(
                    conn,
                    &case.active.case_root,
                    &domain::DataSourceId("source".into()),
                )
                .unwrap(),
                &import_core::projections::input_revision(&source).unwrap(),
                index.generation(),
                index.schema_version(),
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    case
}
fn search(
    conn: &impl persistence_sqlite::CaseWriteAccess,
    case: &fixture::EvidenceCase,
    query: &str,
) -> Vec<domain::file_search::SearchFileHit> {
    search_service::search_files_for_case(
        conn,
        &case.active.case_root,
        &case.active.meta.id,
        &SearchFilesRequest {
            query: query.into(),
            match_path: true,
            entry_type: Default::default(),
            extensions: vec![],
            data_source_ids: vec![],
            sort_key: Default::default(),
            sort_direction: Default::default(),
            offset: 0,
            limit: 100,
            cursor: None,
        },
    )
    .unwrap()
    .items
}

fn reference(
    connection: &impl persistence_sqlite::CaseReadAccess,
    case: &domain::CaseId,
) -> domain::structure::SourceRevisionRef {
    persistence_sqlite::repositories::SourceRevisionRepo::new(connection)
        .current(&case.0, "source")
        .unwrap()
        .0
}

fn input(
    connection: &mut persistence_sqlite::CaseWriteSession,
    root: &std::path::Path,
    case: &domain::CaseId,
) -> app_services::tasks::PreparedTaskInput {
    let source_revision = reference(connection, case);
    app_services::tasks::plan(
        connection,
        root,
        case,
        domain::evidence_task::EvidenceTaskRequest::ContentIndex(
            domain::evidence_task::ContentIndexRequest { source_revision },
        ),
        None,
    )
    .unwrap()
    .input
}

#[test]
fn automatic_search_writer_excludes_a_concurrent_manual_build() {
    let case = setup();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let root = &case.active.case_root;
            let case_id = &case.active.meta.id;
            let prepared = input(connection, root, case_id);
            let path = persistence_source::control::registered_source_index_dir(
                connection,
                root,
                &domain::DataSourceId("source".into()),
            )?;
            let writer = import_core::processing::SearchIndexBuildLock::acquire(&path).unwrap();
            let result = content_index_service::build(
                connection,
                root,
                case_id,
                &prepared,
                &AtomicBool::new(false),
                &|_, _| {},
            );
            assert!(matches!(
                result,
                Err(content_index_service::ContentIndexError::Io(error))
                    if error.kind() == std::io::ErrorKind::WouldBlock
            ));
            drop(writer);
            let summary = content_index_service::build(
                connection,
                root,
                case_id,
                &prepared,
                &AtomicBool::new(false),
                &|_, _| {},
            )
            .unwrap();
            assert!(summary.complete);
            Ok(())
        })
        .unwrap();
}

#[test]
fn complete_generation_reports_every_skip_reason_and_truthful_field_matches() {
    let case = setup();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let summary = {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &AtomicBool::new(false),
                    &|_, _| {},
                )
            }
            .unwrap();
            assert_eq!(
                (
                    summary.indexed,
                    summary.binary,
                    summary.oversized,
                    summary.unreadable,
                    summary.unsupported_encoding,
                    summary.not_applicable,
                    summary.expected
                ),
                (2, 1, 1, 1, 1, 1, 7)
            );
            assert!(summary.complete);
            let content = search(conn, &case, "\"distinctive token\"");
            assert_eq!(content.len(), 1);
            assert_eq!(content[0].matched_sources, ["content"]);
            assert!(content[0]
                .snippet
                .as_deref()
                .unwrap()
                .contains("distinctive token"));
            let name = search(conn, &case, "named");
            assert_eq!(name.len(), 1);
            assert_eq!(name[0].match_source, "filename");
            assert!(!name[0]
                .matched_sources
                .iter()
                .any(|source| source == "content"));
            let artifact = search(conn, &case, "artifactonly");
            assert_eq!(artifact.len(), 1);
            assert_eq!(artifact[0].matched_sources, ["artifactField"]);
            assert_eq!(search(conn, &case, "\"phrase beyond\"").len(), 1);
            let coverage = content_index_service::content_index_coverage(
                conn,
                &case.active.case_root,
                &case.active.meta.id,
                &reference(conn, &case.active.meta.id),
            )
            .unwrap();
            assert!(coverage.summary.complete);
            assert!(!coverage.stale);
            Ok(())
        })
        .unwrap();
}
#[test]
fn cancellation_preserves_the_published_index_and_retries_from_checkpoint() {
    let case = setup();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let cancel = AtomicBool::new(false);
            let result = {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &cancel,
                    &|_, _| cancel.store(true, Ordering::Release),
                )
            };
            assert!(matches!(
                result.unwrap_err(),
                content_index_service::ContentIndexError::Cancelled
            ));
            assert_eq!(search(conn, &case, "named").len(), 1);
            assert!(search(conn, &case, "distinctive").is_empty());
            let before =
                persistence_sqlite::test_fixtures::content_index_checkpoint(&*conn, "source")
                    .unwrap();
            assert!(!before.after_id.is_empty());
            assert!(before.index_opstamp > 0);
            assert!(!before.sealed && !before.published);
            let resumed = {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &AtomicBool::new(false),
                    &|_, _| {},
                )
            }
            .unwrap();
            assert!(resumed.complete);
            assert_eq!(resumed.expected, 7);
            assert_eq!(search(conn, &case, "distinctive").len(), 1);
            let after =
                persistence_sqlite::test_fixtures::content_index_checkpoint(&*conn, "source")
                    .unwrap();
            assert_eq!(after.after_id, before.after_id);
            assert_eq!(after.build_id, before.build_id);
            assert_eq!(after.index_generation, before.index_generation);
            assert!(after.index_opstamp >= before.index_opstamp);
            assert!(after.sealed && after.published && after.directory_published);
            Ok(())
        })
        .unwrap();
}
#[test]
fn changed_input_marks_published_coverage_stale_and_rebuilds_without_old_text() {
    let case = setup();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &AtomicBool::new(false),
                    &|_, _| {},
                )
            }
            .unwrap();
            let path = case.temp.path().join("content-source/named.txt");
            let changed = std::fs::read_to_string(&path)
                .unwrap()
                .replace("distinctive", "replacement");
            std::fs::write(path, changed).unwrap();
            assert!(
                content_index_service::content_index_coverage(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &reference(conn, &case.active.meta.id)
                )
                .unwrap()
                .stale
            );
            {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &AtomicBool::new(false),
                    &|_, _| {},
                )
            }
            .unwrap();
            assert!(search(conn, &case, "distinctive").is_empty());
            assert_eq!(search(conn, &case, "replacement").len(), 1);
            Ok(())
        })
        .unwrap();
}

#[test]
fn directory_switch_without_completion_never_skips_the_remaining_files() {
    let case = setup();
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|conn| {
            let cancel = AtomicBool::new(false);
            {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &cancel,
                    &|_, _| cancel.store(true, Ordering::Release),
                )
            }
            .unwrap_err();
            let current = persistence_source::control::registered_source_index_dir(
                conn,
                &case.active.case_root,
                &domain::DataSourceId("source".into()),
            )
            .unwrap();
            let next = std::fs::read_dir(current.parent().unwrap())
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| {
                    path.file_name()
                        .unwrap()
                        .to_string_lossy()
                        .contains(".content-")
                })
                .unwrap();
            import_core::processing::replace_index_generation(&next, &current).unwrap();
            assert!(
                content_index_service::content_index_coverage(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &reference(conn, &case.active.meta.id)
                )
                .unwrap()
                .stale
            );
            {
                let prepared_input = input(conn, &case.active.case_root, &case.active.meta.id);
                content_index_service::build(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &AtomicBool::new(false),
                    &|_, _| {},
                )
            }
            .unwrap();
            assert_eq!(search(conn, &case, "distinctive").len(), 1);
            assert!(
                !content_index_service::content_index_coverage(
                    conn,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &reference(conn, &case.active.meta.id)
                )
                .unwrap()
                .stale
            );
            Ok(())
        })
        .unwrap();
}

#[test]
fn committed_directory_recovers_after_process_exit_without_reading_evidence_again() {
    sealed_content_index_recovers_after_process_exit(false);
}

#[test]
fn sealed_staging_directory_recovers_without_reading_evidence_again() {
    sealed_content_index_recovers_after_process_exit(true);
}

fn sealed_content_index_recovers_after_process_exit(restore_staging: bool) {
    let case = setup();
    drop(
        persistence_source::runtime::close_source_store(&case.active.case_root, "source").unwrap(),
    );
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "content_index_publication_process_worker",
            "--ignored",
            "--nocapture",
        ])
        .env(
            "FORENSICS_CONTENT_INDEX_PROCESS_ROOT",
            &case.active.case_root,
        )
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(73));
    case.active
        .with_write::<_, persistence_sqlite::DbError>(|connection| {
            let before: String =
                persistence_sqlite::test_fixtures::sealed_unpublished_content_generation(
                    connection,
                )
                .unwrap();
            let reads = std::sync::atomic::AtomicU64::new(0);
            let summary = {
                let prepared_input =
                    input(connection, &case.active.case_root, &case.active.meta.id);
                if restore_staging {
                    use domain::evidence_task::TaskInputIdentity;
                    let TaskInputIdentity::Source {
                        input_fingerprint, ..
                    } = prepared_input.identity()
                    else {
                        panic!("content index should be bound to a source");
                    };
                    let mut key = blake3::Hasher::new();
                    key.update(b"content-workspace-blake3-v1\0");
                    key.update(&6_u64.to_le_bytes());
                    key.update(b"source");
                    key.update(input_fingerprint.as_bytes());
                    let key = key.finalize().to_hex();
                    let current = persistence_source::control::registered_source_index_dir(
                        connection,
                        &case.active.case_root,
                        &domain::DataSourceId("source".into()),
                    )
                    .unwrap();
                    // Emulate exit after sealing, before the directory switch.
                    let staging =
                        current.with_extension(format!("content-{}", &key.as_str()[..32]));
                    std::fs::rename(&current, staging).unwrap();
                }
                content_index_service::build(
                    connection,
                    &case.active.case_root,
                    &case.active.meta.id,
                    &prepared_input,
                    &AtomicBool::new(false),
                    &|_, _| {
                        reads.fetch_add(1, Ordering::Relaxed);
                    },
                )
            }
            .unwrap();
            assert!(summary.complete);
            assert_eq!(reads.load(Ordering::Relaxed), 0);
            let after: String =
                persistence_sqlite::test_fixtures::published_content_generation(connection)
                    .unwrap();
            assert_eq!(before, after);
            assert_eq!(search(connection, &case, "distinctive").len(), 1);
            Ok(())
        })
        .unwrap();
}

#[test]
#[ignore = "process exit worker"]
fn content_index_publication_process_worker() {
    let root =
        std::path::PathBuf::from(std::env::var_os("FORENSICS_CONTENT_INDEX_PROCESS_ROOT").unwrap());
    let active = app_services::cases::open_case(&root).unwrap();
    let mut connection = active.write_session().unwrap();
    persistence_sqlite::test_fixtures::exit_before_content_publication(&connection, 73).unwrap();
    let prepared_input = input(&mut connection, &root, &active.meta.id);
    content_index_service::build(
        &mut connection,
        &root,
        &active.meta.id,
        &prepared_input,
        &AtomicBool::new(false),
        &|_, _| {},
    )
    .unwrap();
}
