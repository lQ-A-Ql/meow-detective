use super::*;
use domain::CaseId;
use domain::{DataSource, DataSourceProvenance, EntryType, FileEntry, FileEntryId};
use persistence_source::repositories::FileRepo;
use persistence_source::{SourceReadSession, SourceWriteSession};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseWriteSession;
use sha2::{Digest, Sha256};

#[path = "parallel_reads_profile.rs"]
mod profile;

#[test]
fn prepared_lvm_open_keeps_admission_failure_typed() {
    use source_kernel::resources::ResourceError;

    let error = prepared_lvm_error(LvmPlanError::Io(ResourceError::Busy.into_io()));
    assert!(matches!(
        ResourceError::find(&error),
        Some(ResourceError::Busy)
    ));
    assert!(matches!(
        prepared_lvm_error(LvmPlanError::Cancelled),
        AnalysisServiceError::Cancelled
    ));
}

#[test]
fn derived_rbd_error_preserves_resource_busy_instead_of_internal_other() {
    use source_kernel::resources::ResourceError;

    let wrapped = std::io::Error::other(ResourceError::Busy.into_io());
    let error = derived_rbd_error(wrapped);
    assert!(matches!(error, AnalysisServiceError::Io(_)));
    assert!(matches!(
        ResourceError::find(&error),
        Some(ResourceError::Busy)
    ));
    assert!(matches!(
        derived_rbd_error(std::io::Error::other("non-resource failure")),
        AnalysisServiceError::Other(_)
    ));
}

#[test]
fn constrained_budget_extraction_consumes_workspace_floor_and_clears_pool() {
    let mut fixture = Fixture::new();
    let session_reservation = evidence_access::file_service::source_read_session_reservation();
    let byte_limit = 192 * MIB + session_reservation.bytes + 4 * MIB;
    let budget = source_kernel::resources::global_pool()
        .bounded_scope(
            Resources {
                bytes: byte_limit,
                metadata: byte_limit,
                readers: 4,
                handles: session_reservation.handles * 4,
                workers: 4,
                catalogs: 1,
                cpu: 4,
                io_domains: 1,
            },
            None,
        )
        .unwrap();
    let pool = budget.pool();
    let _routing = pool.enter();
    let revision = SourceRevisionRepo::new(&fixture.conn)
        .current(&fixture.case.0, &fixture.source.0)
        .unwrap()
        .0;
    let scope = SourceReadScope::acquire(fixture.root.path(), &revision).unwrap();
    let publication =
        source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(
            scope.clone(),
        )
        .unwrap();
    publication.bind_pool(pool.clone());
    let mut source_connection =
        SourceWriteSession::open_registered(&fixture.conn, fixture.root.path(), &fixture.source)
            .unwrap();
    let mut input = crate::analysis_service::AnalysisInput::new(
        &mut fixture.conn,
        &mut source_connection,
        fixture.root.path(),
        scope,
        publication,
        domain::DataSourcePlatform::Linux,
    )
    .unwrap();
    let baseline = crate::analysis_service::AnalysisBaseline::resolve(
        input.case_connection(),
        fixture.root.path(),
        input.scope(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let runtime = AnalysisSourceReadRuntime::default().with_max_workers(Some(2));
    let execution = crate::analysis_service::run_bound_analysis(
        &mut input,
        crate::analysis_service::AnalysisRequest {
            baseline: &baseline,
            categories: &["LinuxJournal", "LinuxLogin", "LinuxCommands"],
            runtime: &runtime,
            run_id: "gate1-constrained-budget",
            cancel: Arc::new(AtomicBool::new(false)),
            browser_password: None,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(execution.dto.artifact_count, 512);
    assert_eq!(execution.retryable_failure_count, 0);
    let peak = pool.snapshot().1;
    assert!(
        peak.bytes <= byte_limit,
        "peak {} exceeded byte limit {}",
        peak.bytes,
        byte_limit
    );
    drop(execution);
    drop(baseline);
    drop(input);
    drop(source_connection);
    drop(runtime);
    assert_eq!(pool.snapshot().0, Resources::default());
}

struct Fixture {
    root: tempfile::TempDir,
    conn: CaseWriteSession,
    source: DataSourceId,
    case: CaseId,
    candidates: Vec<EvidenceCandidate>,
}

impl Fixture {
    fn scope(&self) -> source_kernel::source_runtime::SourceReadScope {
        let reference = SourceRevisionRepo::new(&self.conn)
            .current(&self.case.0, &self.source.0)
            .unwrap()
            .0;
        evidence_access::source_runtime::acquire_catalog_scope(
            &self.conn,
            self.root.path(),
            &reference,
        )
        .unwrap()
    }

    fn new() -> Self {
        let scratch = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/parallel-artifacts");
        std::fs::create_dir_all(&scratch).unwrap();
        let root = tempfile::tempdir_in(scratch).unwrap();
        let evidence = root.path().join("evidence");
        std::fs::create_dir_all(evidence.join("var/log")).unwrap();
        let conn = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        conn.run_migrations().unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        let now = chrono::Utc::now();
        CaseRepo::new(&conn)
            .create(&domain::CaseMeta {
                id: case.clone(),
                name: "Parallel evidence".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: now,
                updated_at: now,
            })
            .unwrap();
        let source = DataSourceId(uuid::Uuid::new_v4().to_string());
        let record = DataSource {
            id: source.clone(),
            name: "Linux".into(),
            kind: DataSourceKind::LogicalDirectory,
            source_path: evidence.clone(),
            imported_at: now,
            provenance: DataSourceProvenance::unknown(),
        };
        let mut storage =
            persistence_source::control::source_storage(&source.0, Some("linux"), None);
        storage.import_state = "ready".into();
        DataSourceRepo::new(&conn)
            .insert_with_storage(&case, &record, &storage)
            .unwrap();
        let control = SourceWriteSession::open_or_create(root.path(), &source).unwrap();
        persistence_source::repositories::DataSourceRepo::new(&control)
            .upsert_source_local_metadata(&case, &record)
            .unwrap();
        let mut candidates = Vec::new();
        let mut digest = Sha256::new();
        let content = b"2026-11-29T00:00:00Z host daemon: actual log line\n".repeat(128);
        for index in 0..4 {
            let path = format!("var/log/messages.{index}");
            std::fs::write(evidence.join(&path), &content).unwrap();
            digest.update(&content);
            let id = FileEntryId(format!("log-{index}"));
            FileRepo::new(&control)
                .insert_batch(&[FileEntry {
                    id: id.clone(),
                    parent_id: None,
                    data_source_id: source.clone(),
                    path: path.clone(),
                    name: format!("messages.{index}"),
                    entry_type: EntryType::File,
                    size: Some(content.len() as u64),
                    ext: None,
                    deleted: false,
                    hidden: false,
                    system: false,
                    encrypted: false,
                    read_only: true,
                    archive: false,
                    unix_mode: Some(0o100644),
                    created_at: None,
                    modified_at: Some(now),
                    accessed_at: None,
                    changed_at: None,
                    hash_sha256: None,
                }])
                .unwrap();
            candidates.push(EvidenceCandidate {
                file_id: id,
                data_source_id: source.0.clone(),
                partition_index: None,
                path,
                size: content.len() as u64,
                catalog_confirms_empty: false,
                encrypted: false,
                content_identity: hex::encode(Sha256::digest(&content)),
                companions: Vec::new(),
                modified_at: Some(now),
                evidence_kind: "log".into(),
                parser: "linux.text_log".into(),
                category: "LinuxArtifacts".into(),
            });
        }
        SourceRevisionRepo::new(&conn)
            .bind(
                &case.0,
                &source.0,
                &domain::structure::SourceRevisionContent::observed(
                    domain::structure::AcquisitionId::new("parallel-capture").unwrap(),
                    content.len() as u64 * 4,
                    Some(hex::encode(digest.finalize())),
                ),
                true,
            )
            .unwrap();
        let store = persistence_source::runtime::require_source_store_for_write(&control).unwrap();
        persistence_source::store::replace_source_generation(
            &store,
            &source.0,
            "import",
            &"a".repeat(64),
        )
        .unwrap();
        let key = persistence_source::test_fixtures::encode_key(
            "projection",
            &[persistence_source::test_fixtures::KeyPart::Text(
                source.0.clone(),
            )],
        )
        .unwrap();
        store
            .write_envelope(
                persistence_source::test_fixtures::KeyspaceName::Meta,
                key,
                &persistence_source::test_fixtures::VersionedEnvelope::new(
                    "source_projection_complete",
                    1,
                    format!("projection:{}", source.0),
                    &source.0,
                    1,
                    source.0.as_bytes().to_vec(),
                ),
                persistence_source::store::PersistMode::SyncAll,
            )
            .unwrap();
        Self {
            root,
            conn,
            source,
            case,
            candidates,
        }
    }

    fn reads(&self, cancel: Arc<AtomicBool>) -> ParallelArtifactReads {
        let scope = self.scope();
        let publication =
            source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(
                scope.clone(),
            )
            .unwrap();
        ParallelArtifactReads::new(
            &self.conn,
            self.root.path(),
            &AnalysisSourceReadRuntime::default(),
            publication,
            cancel,
            scope,
        )
        .unwrap()
    }

    fn bounded_runtime(
        &self,
    ) -> (
        source_kernel::resources::Workspace,
        AnalysisSourceReadRuntime,
        source_kernel::source_runtime::SourcePublicationLease,
    ) {
        let session_handles =
            evidence_access::file_service::source_read_session_reservation().handles;
        let budget = source_kernel::resources::global_pool()
            .bounded_scope(
                Resources {
                    bytes: 512 * MIB,
                    metadata: 512 * MIB,
                    readers: 1,
                    handles: session_handles,
                    workers: 1,
                    cpu: 1,
                    catalogs: 1,
                    io_domains: 1,
                },
                None,
            )
            .unwrap();
        let pool = budget.pool();
        let _routing = pool.enter();
        let revision = SourceRevisionRepo::new(&self.conn)
            .current(&self.case.0, &self.source.0)
            .unwrap()
            .0;
        let scope = SourceReadScope::acquire(self.root.path(), &revision).unwrap();
        let publication =
            source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(scope)
                .unwrap();
        publication.bind_pool(pool);
        let runtime = AnalysisSourceReadRuntime::default().with_max_workers(Some(1));
        (budget, runtime, publication)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(persistence_source::runtime::close_case_source_stores(self.root.path()).unwrap());
    }
}

#[test]
fn bound_analysis_input_rejects_another_sources_connection_before_creating_output() {
    let mut expected = Fixture::new();
    let other = Fixture::new();
    let mut source =
        SourceWriteSession::open_registered(&other.conn, other.root.path(), &other.source).unwrap();
    let generation = persistence_source::control::generation_name(&source).unwrap();
    let scope = expected.scope();
    let publication =
        source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(
            scope.clone(),
        )
        .unwrap();
    let result = crate::analysis_service::AnalysisInput::new(
        &mut expected.conn,
        &mut source,
        expected.root.path(),
        scope,
        publication,
        domain::DataSourcePlatform::Linux,
    );
    assert!(matches!(result, Err(AnalysisServiceError::InvalidInput(_))));
    drop(result);
    assert_eq!(
        persistence_source::control::generation_name(&source).unwrap(),
        generation
    );
    assert_eq!(
        persistence_source::repositories::ArtifactRepo::new(&source)
            .count()
            .unwrap(),
        0
    );
}

#[test]
fn bound_analysis_input_rejects_another_sources_publication_lease() {
    let mut expected = Fixture::new();
    let other = Fixture::new();
    let mut source =
        SourceWriteSession::open_registered(&expected.conn, expected.root.path(), &expected.source)
            .unwrap();
    let scope = expected.scope();
    let other_scope = other.scope();
    let publication =
        source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(other_scope)
            .unwrap();
    assert!(crate::analysis_service::AnalysisInput::new(
        &mut expected.conn,
        &mut source,
        expected.root.path(),
        scope,
        publication,
        domain::DataSourcePlatform::Linux,
    )
    .is_err());
}

#[test]
fn independent_native_log_readers_run_concurrently_and_keep_exact_source_bytes() {
    let fixture = Fixture::new();
    let reads = fixture.reads(Arc::new(AtomicBool::new(false)));
    let barrier = std::sync::Barrier::new(4);
    std::thread::scope(|scope| {
        let mut threads = Vec::new();
        for candidate in &fixture.candidates {
            let CandidateSource::Deferred(open) =
                reads.deferred(candidate, candidate.size as usize).unwrap()
            else {
                panic!("log must be submitted as an independent read");
            };
            let barrier = &barrier;
            threads.push(scope.spawn(move || {
                let mut reader: Box<dyn Read> = match open().unwrap() {
                    CandidateSource::Seekable(reader) => reader,
                    CandidateSource::Reader(reader) => reader,
                    _ => panic!("native log uses a stream"),
                };
                barrier.wait();
                let mut bytes = Vec::new();
                reader.read_to_end(&mut bytes).unwrap();
                assert_eq!(
                    bytes,
                    b"2026-11-29T00:00:00Z host daemon: actual log line\n".repeat(128)
                );
            }));
        }
        for thread in threads {
            thread.join().unwrap();
        }
    });
    assert_eq!(reads.metrics.peak.load(Ordering::Relaxed), 4);
    assert_eq!(reads.metrics.active.load(Ordering::Relaxed), 0);
}

#[test]
fn active_parallel_streams_reject_cancellation_and_source_revocation() {
    for revoked in [false, true] {
        let fixture = Fixture::new();
        let cancel = Arc::new(AtomicBool::new(false));
        let reads = fixture.reads(cancel.clone());
        let CandidateSource::Deferred(open) = reads.deferred(&fixture.candidates[0], 64).unwrap()
        else {
            panic!("deferred log")
        };
        let mut reader: Box<dyn Read> = match open().unwrap() {
            CandidateSource::Seekable(reader) => reader,
            CandidateSource::Reader(reader) => reader,
            _ => panic!("native stream"),
        };
        if revoked {
            source_kernel::source_runtime::invalidate_source(&fixture.case.0, &fixture.source.0);
        } else {
            cancel.store(true, Ordering::Release);
        }
        assert!(reader.read(&mut [0u8; 16]).is_err());
    }
}

#[test]
fn sequential_candidates_reuse_connections_and_bound_descriptor_metadata_sessions() {
    let fixture = Fixture::new();
    let reads = fixture.reads(Arc::new(AtomicBool::new(false)));
    let read = |candidate: &EvidenceCandidate| {
        let mut reader: Box<dyn Read> =
            match reads.open(candidate, candidate.size as usize).unwrap() {
                CandidateSource::Seekable(reader) => reader,
                CandidateSource::Reader(reader) => reader,
                _ => panic!("log uses a stream"),
            };
        let mut bytes = Vec::new();
        reader.read_to_end(&mut bytes).unwrap();
        assert_eq!(
            bytes,
            b"2026-11-29T00:00:00Z host daemon: actual log line\n".repeat(128)
        );
    };
    read(&fixture.candidates[0]);
    persistence_source::instrumentation::enable();
    persistence_source::instrumentation::reset();
    for candidate in &fixture.candidates {
        read(candidate);
    }
    let counters = persistence_source::instrumentation::snapshot();
    assert_eq!(
        reads.metrics.opens.load(Ordering::Relaxed),
        fixture.candidates.len() as u64 + 1
    );
    assert_eq!(counters.scan_calls, 0);
    assert_eq!(counters.written_actions, 0);
    assert_eq!(reads.metrics.session_opens.load(Ordering::Relaxed), 1);
    assert_eq!(reads.sessions.lock().unwrap().len(), 1);
}

#[test]
fn extraction_buffers_and_actual_log_reader_account_for_one_native_worker() {
    let mut fixture = Fixture::new();
    let (budget, runtime, publication) = fixture.bounded_runtime();
    let pool = budget.pool();
    let _routing = pool.enter();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut source_connection =
        SourceWriteSession::open_registered(&fixture.conn, fixture.root.path(), &fixture.source)
            .unwrap();
    let scope = fixture.scope();
    let input = crate::analysis_service::AnalysisInput::new(
        &mut fixture.conn,
        &mut source_connection,
        fixture.root.path(),
        scope.clone(),
        publication.clone(),
        domain::DataSourcePlatform::Linux,
    )
    .unwrap();
    let buffers = input.admit_extraction(192, &cancel).unwrap();
    assert!(pool.snapshot().0.bytes >= 192 * MIB);
    assert_eq!(pool.snapshot().0.workers, 0);
    assert_eq!(pool.snapshot().0.cpu, 0);
    let reads = ParallelArtifactReads::new(
        input.case_connection(),
        fixture.root.path(),
        &runtime,
        publication,
        cancel,
        scope,
    )
    .unwrap();
    let mut reader: Box<dyn Read> = match reads
        .open(&fixture.candidates[0], fixture.candidates[0].size as usize)
        .unwrap()
    {
        CandidateSource::Seekable(reader) => reader,
        CandidateSource::Reader(reader) => reader,
        _ => panic!("the actual native log uses its streaming reader"),
    };
    let charged = pool.snapshot().0;
    assert_eq!(charged.workers, 1);
    assert_eq!(charged.readers, 1);
    assert_eq!(
        charged.handles,
        evidence_access::file_service::source_read_session_reservation().handles
    );
    let mut bytes = Vec::new();
    reader.read_to_end(&mut bytes).unwrap();
    assert_eq!(
        bytes,
        b"2026-11-29T00:00:00Z host daemon: actual log line\n".repeat(128)
    );
    drop(reader);
    assert_eq!(pool.snapshot().0.workers, 0);
    assert_eq!(pool.snapshot().0.readers, 0);
    assert_eq!(
        pool.snapshot().0.handles,
        evidence_access::file_service::source_read_session_reservation().handles
    );
    assert!(pool.snapshot().0.bytes >= 192 * MIB);
    drop(reads);
    drop(buffers);
    drop(input);
    drop(source_connection);
    drop(runtime);
    assert_eq!(pool.snapshot().0, Resources::default());
    assert_eq!(pool.snapshot().1.workers, 1);
}

#[test]
fn one_cpu_native_extraction_publishes_all_log_records_within_its_run_budget() {
    let mut fixture = Fixture::new();
    let (budget, runtime, publication) = fixture.bounded_runtime();
    let pool = budget.pool();
    let _routing = pool.enter();
    let mut source_connection =
        SourceWriteSession::open_registered(&fixture.conn, fixture.root.path(), &fixture.source)
            .unwrap();
    let scope = fixture.scope();
    let mut input = crate::analysis_service::AnalysisInput::new(
        &mut fixture.conn,
        &mut source_connection,
        fixture.root.path(),
        scope,
        publication,
        domain::DataSourcePlatform::Linux,
    )
    .unwrap();
    let baseline = crate::analysis_service::AnalysisBaseline::resolve(
        input.case_connection(),
        fixture.root.path(),
        input.scope(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let execution = crate::analysis_service::run_bound_analysis(
        &mut input,
        crate::analysis_service::AnalysisRequest {
            baseline: &baseline,
            categories: &["LinuxArtifacts"],
            runtime: &runtime,
            run_id: "one-native-worker",
            cancel: Arc::new(AtomicBool::new(false)),
            browser_password: None,
        },
        |_| {},
    )
    .unwrap();
    assert_eq!(
        execution.retryable_failure_count, 0,
        "{:?}",
        execution.dto.warnings
    );
    assert_eq!(
        execution.dto.diagnostic_counts.read_failures, 0,
        "{:?}",
        execution.dto.warnings
    );
    assert_eq!(execution.dto.diagnostic_counts.corrupt_inputs, 0);
    assert_eq!(execution.dto.artifact_count, 512);
    assert_eq!(execution.dto.scanned_count, 4);
    assert_eq!(execution.dto.checkpoint_hit_count, 0);
    let peak = pool.snapshot().1;
    assert_eq!(peak.workers, 1);
    assert_eq!(peak.readers, 1);
    assert_eq!(
        peak.handles,
        evidence_access::file_service::source_read_session_reservation().handles
    );
    assert!(peak.bytes <= 512 * MIB);
    assert!(peak.cpu <= 1);
    let control = SourceReadSession::open_registered(
        input.case_connection(),
        fixture.root.path(),
        &fixture.source,
    )
    .unwrap();
    assert_eq!(
        persistence_source::repositories::ArtifactRepo::new(&control)
            .count()
            .unwrap(),
        512
    );
    drop(control);
    drop(baseline);
    drop(input);
    drop(source_connection);
    drop(runtime);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn cached_read_session_rejects_source_revocation_before_the_next_candidate() {
    let fixture = Fixture::new();
    let reads = fixture.reads(Arc::new(AtomicBool::new(false)));
    let reader = reads.open(&fixture.candidates[0], 64).unwrap();
    drop(reader);
    source_kernel::source_runtime::invalidate_source(&fixture.case.0, &fixture.source.0);
    assert!(reads.open(&fixture.candidates[1], 64).is_err());
    assert_eq!(reads.metrics.session_opens.load(Ordering::Relaxed), 1);
}

#[test]
fn production_parallel_extraction_preserves_every_line_without_reusing_unconfirmed_checkpoints() {
    let mut fixture = Fixture::new();
    let mut run = || {
        let mut control = SourceWriteSession::open_registered(
            &fixture.conn,
            fixture.root.path(),
            &fixture.source,
        )
        .unwrap();
        let scope = fixture.scope();
        let publication =
            source_kernel::source_runtime::SourcePublicationLease::acquire_verified_scope(
                scope.clone(),
            )
            .unwrap();
        let mut input = crate::analysis_service::AnalysisInput::new(
            &mut fixture.conn,
            &mut control,
            fixture.root.path(),
            scope,
            publication,
            domain::DataSourcePlatform::Linux,
        )
        .unwrap();
        let baseline = crate::analysis_service::AnalysisBaseline::resolve(
            input.case_connection(),
            fixture.root.path(),
            input.scope(),
            &AtomicBool::new(false),
        )
        .unwrap();
        crate::analysis_service::run_bound_analysis(
            &mut input,
            crate::analysis_service::AnalysisRequest {
                baseline: &baseline,
                categories: &["LinuxArtifacts"],
                runtime: &AnalysisSourceReadRuntime::default(),
                cancel: Arc::new(AtomicBool::new(false)),
                run_id: "parallel-checkpoints",
                browser_password: None,
            },
            |_| {},
        )
        .unwrap()
    };
    let first = run();
    assert_eq!(first.retryable_failure_count, 0, "{:?}", first.dto.warnings);
    assert_eq!(first.dto.artifact_count, 512);
    assert_eq!(first.dto.scanned_count, 4);
    assert_eq!(first.dto.checkpoint_hit_count, 0);
    let second = run();
    assert_eq!(second.retryable_failure_count, 0);
    assert_eq!(second.dto.checkpoint_hit_count, 0);
    assert_eq!(second.dto.scanned_count, 4);
    let control =
        SourceReadSession::open_registered(&fixture.conn, fixture.root.path(), &fixture.source)
            .unwrap();
    assert_eq!(
        persistence_source::repositories::ArtifactRepo::new(&control)
            .count()
            .unwrap(),
        512
    );
}

#[test]
fn parallel_source_revocation_rejects_publication_after_readers_finish() {
    let mut fixture = Fixture::new();
    let reads = fixture.reads(Arc::new(AtomicBool::new(false)));
    let case_id = fixture.case.clone();
    let source_id = fixture.source.clone();
    let result: persistence_sqlite::DbResult<()> =
        reads
            .publication
            .with_case_fence(&mut fixture.conn, |connection| {
                connection.with_immediate_tx(|transaction| {
                    let mut case = CaseRepo::new(transaction).find_by_id(&case_id)?.unwrap();
                    case.notes = Some("pending analysis result".into());
                    CaseRepo::new(transaction).update(&case)?;
                    source_kernel::source_runtime::invalidate_source(&case_id.0, &source_id.0);
                    Ok(())
                })
            });
    assert!(result.is_err());
    let case = CaseRepo::new(&fixture.conn)
        .find_by_id(&fixture.case)
        .unwrap()
        .unwrap();
    assert!(case.notes.is_none());
}
