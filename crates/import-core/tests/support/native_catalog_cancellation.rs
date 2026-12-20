use std::sync::atomic::AtomicU64;

use import_core::catalog::ImportEventSink;
use persistence_source::store::SourceBuildLayout;
use persistence_source::test_fixtures::SOURCE_GENERATION_MANIFEST_FILE;
use persistence_source::test_fixtures::SOURCE_GENERATION_SEAL_FILE;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;

use super::*;

#[derive(Clone, Copy)]
enum CancelAt {
    ExitBeforeFinish,
    ExitAfterFinish,
    ExitAfterSeal,
    ExitAfterRename,
    ExitAfterCommit,
    Merge,
    Projection,
    Verification,
    Verified,
}

struct CatalogCancellation<'a> {
    cancel: &'a AtomicBool,
    stage: CancelAt,
    triggered: AtomicBool,
    verified_records: AtomicU64,
}

impl<'a> CatalogCancellation<'a> {
    fn new(cancel: &'a AtomicBool, stage: CancelAt) -> Self {
        Self {
            cancel,
            stage,
            triggered: AtomicBool::new(false),
            verified_records: AtomicU64::new(0),
        }
    }
}

impl ImportEventSink for CatalogCancellation<'_> {
    fn job_progress(&self, _job: &str, _progress: u32, detail: &str) {
        let at_stage = match self.stage {
            CancelAt::ExitBeforeFinish if detail == "Merging partitions..." => {
                std::process::exit(71)
            }
            CancelAt::ExitAfterFinish if detail == "Projecting queryable records..." => {
                std::process::exit(72)
            }
            CancelAt::ExitAfterSeal if detail == "Catalog generation verified" => {
                std::process::exit(73)
            }
            CancelAt::ExitAfterRename if detail == "Queryable record projection completed" => {
                std::process::exit(74)
            }
            CancelAt::ExitBeforeFinish
            | CancelAt::ExitAfterFinish
            | CancelAt::ExitAfterSeal
            | CancelAt::ExitAfterRename
            | CancelAt::ExitAfterCommit => false,
            CancelAt::Merge => detail == "Merging partitions...",
            CancelAt::Projection => detail == "Projecting queryable records...",
            CancelAt::Verification => {
                if let Some(records) = detail.strip_prefix("Verifying catalog generation: records=")
                {
                    let count = records.split_whitespace().next().unwrap().parse().unwrap();
                    self.verified_records.store(count, Ordering::Release);
                    true
                } else {
                    false
                }
            }
            CancelAt::Verified => detail == "Catalog generation verified",
        };
        if at_stage {
            self.triggered.store(true, Ordering::Release);
            self.cancel.store(true, Ordering::Release);
        }
    }

    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, _: u32) {}
    fn data_source_imported(&self, _: &str, _: &domain::source_query::DataSourceSummary, _: &str) {}
    fn import_phase_progress(&self, _: &domain::import::ImportPhaseProgress) {}
    fn import_partial_result(&self, _: &domain::import::PartialResult) {}
    fn cache_index_status(&self, _: &domain::import::IndexCacheStatus) {}
    fn job_cancellation(&self, _: &domain::import::JobCancellation) {}
}

fn cancel_catalog(fixture: &mut Fixture, stage: CancelAt) -> u64 {
    let cancel = Arc::clone(&fixture.cancel);
    let sink = CatalogCancellation::new(&cancel, stage);
    let mut request = fixture.request(fixture.observe());
    request.event_sink = Some(&sink);
    let error = build_native_catalog(request).unwrap_err();
    assert!(
        domain::error::ServiceErrorCategory::category(&error)
            == domain::error::ErrorCategory::Cancelled,
        "{error}"
    );
    assert!(sink.triggered.load(Ordering::Acquire));
    assert!(fixture.cancel.load(Ordering::Acquire));
    assert!(!fixture.connection.in_transaction());
    let operation = StorageControlRepo::new(&fixture.connection)
        .find_operation(&import_core::catalog::source_import_operation_id(
            &fixture.source.id,
            &fixture.job,
        ))
        .unwrap()
        .unwrap();
    assert_eq!(operation.state, StorageOperationState::Cancelled);
    assert_eq!(operation.last_error_code.as_deref(), Some("CANCELLED"));
    assert!(operation.expected_batch_digest.is_none());
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "cancelled"
    );
    sink.verified_records.load(Ordering::Acquire)
}

fn layout(fixture: &Fixture) -> SourceBuildLayout {
    SourceBuildLayout::for_case_source(fixture.root.path(), &fixture.source.id.0, &fixture.job.0)
        .unwrap()
}

struct PublicationExit;

impl tracing::Subscriber for PublicationExit {
    fn enabled(&self, metadata: &tracing::Metadata<'_>) -> bool {
        metadata
            .target()
            .ends_with("import_pipeline::source_publication")
            && metadata.fields().field("transaction_ms").is_some()
            && metadata.fields().field("admission_ms").is_some()
    }
    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        unreachable!()
    }
    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}
    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}
    fn event(&self, event: &tracing::Event<'_>) {
        if self.enabled(event.metadata()) {
            std::process::exit(75);
        }
    }
    fn enter(&self, _: &tracing::span::Id) {}
    fn exit(&self, _: &tracing::span::Id) {}
}

#[test]
fn direct_catalog_process_exit_reopens_durable_boundaries() {
    if let Some(root) = std::env::var_os("NTFS_CATALOG_CHILD_ROOT") {
        let root = PathBuf::from(root);
        let case_id = CaseId(std::env::var("NTFS_CATALOG_CHILD_CASE").unwrap());
        let job = JobId(std::env::var("NTFS_CATALOG_CHILD_JOB").unwrap());
        let mut connection = CaseWriteSession::open_existing(&root.join("app.db")).unwrap();
        let source = DataSourceRepo::new(&connection)
            .find_by_case(&case_id)
            .unwrap()
            .pop()
            .unwrap();
        let config = prepare_import_source_config_with_kind(
            source.source_path.to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            Some(DataSourceKind::Raw),
        )
        .unwrap();
        let stage = match std::env::var("NTFS_CATALOG_CHILD_STAGE").unwrap().as_str() {
            "71" => CancelAt::ExitBeforeFinish,
            "72" => CancelAt::ExitAfterFinish,
            "73" => CancelAt::ExitAfterSeal,
            "74" => CancelAt::ExitAfterRename,
            "75" => CancelAt::ExitAfterCommit,
            _ => unreachable!(),
        };
        let cancel = Arc::new(AtomicBool::new(false));
        let sink = CatalogCancellation::new(&cancel, stage);
        let _guard = matches!(stage, CancelAt::ExitAfterCommit)
            .then(|| tracing::subscriber::set_default(PublicationExit));
        build_native_catalog(NativeCatalogRequest {
            connection: &mut connection,
            case_id: &case_id,
            case_root: &root,
            source: &source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(AcquisitionId(source.id.0.clone())),
            cancel: &cancel,
            deadline_unix_ms: None,
            max_workers: Some(2),
            event_sink: Some(&sink),
            profiler: None,
            validate_publication: None,
        })
        .unwrap();
        panic!("child did not reach its interruption point");
    }
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("crash.raw");
    std::fs::write(&path, super::ntfs_fixture::image(96)).unwrap();
    for stage in [71, 72, 73, 74, 75] {
        let mut fixture = Fixture::new(&path, DataSourceKind::Raw);
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .arg("--exact")
            .arg("cancellation::direct_catalog_process_exit_reopens_durable_boundaries")
            .env("NTFS_CATALOG_CHILD_ROOT", fixture.root.path())
            .env("NTFS_CATALOG_CHILD_CASE", &fixture.case_id.0)
            .env("NTFS_CATALOG_CHILD_JOB", &fixture.job.0)
            .env("NTFS_CATALOG_CHILD_STAGE", stage.to_string())
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(stage));
        let layout = layout(&fixture);
        if stage >= 73 {
            verify_interrupted_publication(&fixture, &layout, stage);
            continue;
        }
        assert_eq!(
            layout.build_path().join("native-write-incomplete").exists(),
            stage == 71
        );
        assert!(!layout.published_path().exists());
        let result = build_native_catalog(fixture.request(fixture.observe())).unwrap();
        assert_eq!(result.counts.files, 81);
        assert_eq!(catalog_rows(&fixture), 82);
        assert_catalog_only(&fixture, &result);
    }
}

fn verify_interrupted_publication(fixture: &Fixture, layout: &SourceBuildLayout, stage: i32) {
    let path = if stage == 73 {
        assert!(!layout.published_path().exists());
        layout.build_path()
    } else {
        assert!(!layout.build_path().exists());
        layout.published_path()
    };
    let store = persistence_source::store::open_store_default(&path).unwrap();
    let manifest = persistence_source::store::verify_source_generation_with_control(
        &store,
        &fixture.source.id.0,
        &fixture.cancel,
        |_, _| {},
    )
    .unwrap();
    drop(store);
    assert_eq!(manifest.attempt_id, fixture.job.0);
    let storage = DataSourceRepo::new(&fixture.connection)
        .find_storage(&fixture.source.id)
        .unwrap()
        .unwrap();
    if stage < 75 {
        assert_eq!(storage.import_state, "importing");
        return;
    }
    assert_eq!(storage.import_state, "ready");
    for expected in [1, 0] {
        let count = import_core::catalog::recover_catalog_handoffs(
            &fixture.connection,
            fixture.root.path(),
            &fixture.case_id.0,
            &fixture.cancel,
        )
        .unwrap();
        assert_eq!(count, expected);
    }
    let (revision, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    let capture = SourceCaptureRef::new(revision, content.acquisition_id).unwrap();
    let result = import_core::catalog::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(result.publication.manifest, manifest);
    assert_eq!(result.counts.files, 81);
}

fn retry(fixture: &mut Fixture) -> CatalogBuildResult {
    fixture.cancel.store(false, Ordering::Release);
    fixture.job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "native_catalog")
        .unwrap();
    build_native_catalog(fixture.request(fixture.observe())).unwrap()
}

#[test]
fn completed_generic_checkpoint_is_merged_on_retry_without_pending_readers() {
    let path = fixture_path("public-medium/iso/medium.iso");
    let mut fixture = Fixture::new(&path, DataSourceKind::Raw);
    cancel_catalog(&mut fixture, CancelAt::Projection);
    let first = layout(&fixture);
    assert!(!first.published_path().exists());
    assert!(first.build_path().is_dir());
    let result = retry(&mut fixture);
    assert_catalog_only(&fixture, &result);
    assert!(result.counts.files > 0);
    assert!(namespace_paths(&fixture, &result).len() > 1);
}

#[test]
fn cancelled_direct_catalog_rebuilds_in_a_new_attempt() {
    let workspace = tempfile::tempdir().unwrap();
    let path = workspace.path().join("recover.E01");
    super::ntfs_fixture::write_e01(&path, &super::ntfs_fixture::image(96)).unwrap();
    let mut fixture = Fixture::new(&path, DataSourceKind::E01);
    cancel_catalog(&mut fixture, CancelAt::Merge);
    let first = layout(&fixture);
    assert!(first.build_path().join("native-write-incomplete").exists());
    assert!(!first.published_path().exists());
    fixture.cancel.store(false, Ordering::Release);
    let repeated = build_native_catalog(fixture.request(fixture.observe())).unwrap_err();
    assert!(matches!(
        repeated,
        NativeCatalogError::SourceOperationMismatch
    ));
    assert!(first.build_path().join("native-write-incomplete").exists());
    let result = retry(&mut fixture);
    assert_eq!(result.counts.files, 81);
    assert_eq!(result.counts.directories, 1);
    assert_eq!(catalog_rows(&fixture), 82);
    assert_ne!(result.publication.manifest.attempt_id, first.attempt_id());
}

fn large_directory() -> tempfile::TempDir {
    let workspace = repository().join("target/test-workspaces/catalog-cancellation");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    for index in 0..4_100 {
        std::fs::write(
            root.path().join(format!("entry-{index:05}.txt")),
            format!("native catalog {index}\n"),
        )
        .unwrap();
    }
    root
}

fn catalog_rows(fixture: &Fixture) -> u64 {
    let source =
        persistence_source::control::open_source_db(fixture.root.path(), &fixture.source.id)
            .unwrap();
    persistence_source::repositories::FileRepo::new(&source)
        .count_by_data_source(&fixture.source.id)
        .unwrap()
}

#[test]
fn projection_progress_cancellation_keeps_the_first_generation_unpublished() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    cancel_catalog(&mut fixture, CancelAt::Projection);
    let layout = layout(&fixture);
    assert!(catalog_rows(&fixture) > 0);
    assert!(layout.build_path().is_dir());
    assert!(!layout.published_path().exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_SEAL_FILE)
        .exists());
}

#[test]
fn native_digest_page_cancellation_keeps_a_large_catalog_unpublished() {
    let input = large_directory();
    let mut fixture = Fixture::new(input.path(), DataSourceKind::LogicalDirectory);
    let processed = cancel_catalog(&mut fixture, CancelAt::Verification);
    assert_eq!(processed, 4_096);
    assert!(catalog_rows(&fixture) > processed);
    let layout = layout(&fixture);
    assert!(!layout.published_path().exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .exists());
    assert!(!layout
        .build_path()
        .join(SOURCE_GENERATION_SEAL_FILE)
        .exists());
}

#[test]
fn cancellation_after_verification_prevents_moving_the_generation_to_its_final_path() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    cancel_catalog(&mut fixture, CancelAt::Verified);
    let layout = layout(&fixture);
    assert!(layout
        .build_path()
        .join(SOURCE_GENERATION_MANIFEST_FILE)
        .is_file());
    assert!(layout
        .build_path()
        .join(SOURCE_GENERATION_SEAL_FILE)
        .is_file());
    assert!(!layout.published_path().exists());
    let source =
        persistence_source::control::open_source_db(fixture.root.path(), &fixture.source.id)
            .unwrap();
    assert_eq!(
        persistence_source::control::generation_name(&source).unwrap(),
        format!("source.fjall.build.{}", fixture.job.0)
    );
}

#[test]
fn published_catalog_rebuild_is_rejected_without_mutating_generation() {
    let input = large_directory();
    let mut fixture = Fixture::new(input.path(), DataSourceKind::LogicalDirectory);
    let first = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    let published = layout(&fixture).published_path();
    let manifest = std::fs::read(published.join(SOURCE_GENERATION_MANIFEST_FILE)).unwrap();
    let seal = std::fs::read(published.join(SOURCE_GENERATION_SEAL_FILE)).unwrap();
    fixture.job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "native_catalog")
        .unwrap();
    let error = build_native_catalog(fixture.request(fixture.observe())).unwrap_err();
    assert!(matches!(
        error,
        NativeCatalogError::PublishedCatalogImmutable
    ));
    assert!(!fixture.cancel.load(Ordering::Acquire));
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "ready"
    );
    assert!(StorageControlRepo::new(&fixture.connection)
        .find_operation(&import_core::catalog::source_import_operation_id(
            &fixture.source.id,
            &fixture.job,
        ))
        .unwrap()
        .is_none());
    assert_eq!(
        std::fs::read(published.join(SOURCE_GENERATION_MANIFEST_FILE)).unwrap(),
        manifest
    );
    assert_eq!(
        std::fs::read(published.join(SOURCE_GENERATION_SEAL_FILE)).unwrap(),
        seal
    );
    let previous: persistence_source::store::SourceGenerationManifest =
        serde_json::from_slice(&manifest).unwrap();
    assert_eq!(previous, first.publication.manifest);
    assert_eq!(catalog_rows(&fixture), 4_101);
}
