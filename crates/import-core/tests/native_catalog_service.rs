use std::{
    collections::BTreeSet,
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::{
    structure::{AcquisitionId, SourceCaptureRef, SourceRevisionContent},
    CaseId, CaseMeta, DataSource, DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::catalog::build_native_catalog;
use import_core::catalog::CatalogBuildResult;
use import_core::catalog::CatalogContent;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogError;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::pipeline::ImportSourceConfig;
use persistence_source::repositories::DataSourceRepo as SourceDataSourceRepo;
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::CaseWriteSession;

#[path = "support/native_catalog_cancellation.rs"]
mod cancellation;
#[path = "support/native_catalog_control.rs"]
mod control;
#[path = "support/import_ntfs_fixture.rs"]
mod ntfs_fixture;

struct Fixture {
    root: tempfile::TempDir,
    connection: CaseWriteSession,
    case_id: CaseId,
    source: DataSource,
    config: ImportSourceConfig,
    job: JobId,
    cancel: Arc<AtomicBool>,
}

impl Fixture {
    fn new(path: &Path, kind: DataSourceKind) -> Self {
        let workspace = repository().join("target/test-workspaces/native-catalog-service");
        std::fs::create_dir_all(&workspace).unwrap();
        let root = tempfile::Builder::new()
            .prefix("catalog-")
            .tempdir_in(workspace)
            .unwrap();
        let (connection, case_id) = create_case(root.path(), "Native catalog");
        let platform = if kind == DataSourceKind::AndroidSparse {
            DataSourcePlatform::Android
        } else {
            DataSourcePlatform::Linux
        };
        let config = prepare_import_source_config_with_kind(
            path.to_str().unwrap(),
            platform,
            None,
            Some(kind.clone()),
        )
        .unwrap();
        let source = evidence_access::datasource_service::attach_data_source_with_storage(
            &connection,
            &case_id,
            &config.source_name,
            path,
            kind,
            platform,
            None,
        )
        .unwrap();
        let job = JobRepo::new(&connection)
            .create(&case_id.0, "native_catalog")
            .unwrap();
        Self {
            root,
            connection,
            case_id,
            source,
            config,
            job,
            cancel: Arc::new(AtomicBool::new(false)),
        }
    }

    fn request(&mut self, policy: CatalogInputPolicy) -> NativeCatalogRequest<'_> {
        NativeCatalogRequest {
            connection: &mut self.connection,
            case_id: &self.case_id,
            case_root: self.root.path(),
            source: &self.source,
            job_id: &self.job,
            import_config: self.config.clone(),
            input_policy: policy,
            cancel: &self.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: None,
        }
    }

    fn observe(&self) -> CatalogInputPolicy {
        CatalogInputPolicy::Observe(AcquisitionId(self.source.id.0.clone()))
    }

    fn freeze(&mut self) -> SourceCaptureRef {
        let factory = evidence_access::source_runtime::open_factory(
            &self.source.source_path,
            &self.source.kind,
        )
        .unwrap();
        let content = evidence_access::source_runtime::capture_source_content_factory(
            &self.source.source_path,
            &self.source.kind,
            &factory,
            &self.cancel,
        )
        .unwrap();
        let acquisition = AcquisitionId(self.source.id.0.clone());
        let revision = self
            .connection
            .with_immediate_tx(|transaction| {
                SourceRevisionRepo::new(transaction).bind(
                    &self.case_id.0,
                    &self.source.id.0,
                    &SourceRevisionContent::observed(
                        acquisition.clone(),
                        content.logical_size,
                        Some(content.metadata_identity()),
                    ),
                    false,
                )
            })
            .unwrap();
        let mut source =
            persistence_source::control::open_source_db(self.root.path(), &self.source.id).unwrap();
        source
            .with_immediate_tx(|transaction| {
                SourceDataSourceRepo::new(transaction)
                    .upsert_source_local_metadata(&self.case_id, &self.source)?;
                evidence_access::source_runtime::persist_registered_content(
                    transaction,
                    &revision,
                    &content,
                )
            })
            .unwrap();
        SourceCaptureRef::new(revision, acquisition).unwrap()
    }
}

fn create_case(root: &Path, name: &str) -> (CaseWriteSession, CaseId) {
    let mut connection = CaseWriteSession::open_or_create(&root.join("app.db")).unwrap();
    connection.run_migrations().unwrap();
    let case_id = CaseId(uuid::Uuid::new_v4().to_string());
    let now = chrono::Utc::now();
    connection
        .with_immediate_tx(|transaction| {
            CaseRepo::new(transaction).create(&CaseMeta {
                id: case_id.clone(),
                name: name.into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: now,
                updated_at: now,
            })
        })
        .unwrap();
    (connection, case_id)
}

fn repository() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

fn fixture_path(relative: &str) -> PathBuf {
    repository().join("testdata/fixtures").join(relative)
}

fn bootstrap_fixture(path: &Path, kind: DataSourceKind) -> (Fixture, SourceCaptureRef) {
    use domain::structure::{
        ReadPriority, StructureBootstrapResult, StructureBootstrapSourceKind, StructureGoal,
        StructureImportAnalysisMode, StructureImportOptions, StructureInputRef, StructureIntakeRef,
        StructureResourcePolicy, StructureSourceImportOptions, StructureSubmission,
        VersionSelection,
    };
    use structure_runtime::intake::execute_structure_intake;
    use structure_runtime::intake::prepare_structure_intake;
    use structure_runtime::intake::PrepareStructureIntake;
    use structure_runtime::intake::StructureIntakeExecution;

    let workspace = repository().join("target/test-workspaces/native-catalog-bootstrap");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    let (mut connection, case_id) = create_case(root.path(), "Bootstrap to catalog");
    let input = StructureIntakeRef {
        case_id: case_id.0.clone(),
        ticket_id: uuid::Uuid::new_v4().to_string(),
        source_id: uuid::Uuid::new_v4().to_string(),
        acquisition_id: AcquisitionId(uuid::Uuid::new_v4().to_string()),
    };
    let submission = StructureSubmission {
        case_id: case_id.0.clone(),
        inputs: vec![StructureInputRef::Intake {
            intake: input.clone(),
        }],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        resource_policy: StructureResourcePolicy {
            bytes: 32 * 1024 * 1024,
            readers: 2,
            handles: 4,
            cpu: 1,
            io_domains: 1,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 32,
            page_rows: 512,
            page_bytes: 4096,
        },
        adapter_hints: BTreeSet::new(),
        import_options: Some(StructureImportOptions {
            sources: vec![StructureSourceImportOptions {
                source_id: input.source_id.clone(),
                source_kind: kind.clone(),
                platform: DataSourcePlatform::Linux,
                profile: None,
                import_set: None,
            }],
            analysis_mode: StructureImportAnalysisMode::MetadataOnly,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
        }),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let definition = prepare_structure_intake(PrepareStructureIntake {
        connection: &mut connection,
        active_case_id: &case_id,
        submission: &submission,
        input: &input,
        source_kind: if kind == DataSourceKind::E01 {
            StructureBootstrapSourceKind::E01File
        } else {
            StructureBootstrapSourceKind::RawFile
        },
        source_path: path,
    })
    .unwrap();
    let result = execute_structure_intake(StructureIntakeExecution {
        connection: &mut connection,
        case_root: root.path(),
        active_case_id: &case_id,
        definition: &definition,
        owner_id: "native-catalog-bootstrap",
        deadline_unix_ms: None,
        validate_publication: None,
        cancel: &cancel,
    })
    .unwrap();
    let capture = match result {
        StructureBootstrapResult::Observed { receipt } => receipt.capture.clone(),
        StructureBootstrapResult::Frozen { .. } => panic!("RAW/E01 input must be observed"),
        StructureBootstrapResult::Failed { failure, .. } => panic!("{failure:?}"),
    };
    let source = DataSourceRepo::new(&connection)
        .find_by_case(&case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id.0 == input.source_id)
        .unwrap();
    let mut config = prepare_import_source_config_with_kind(
        source.source_path.to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(kind),
    )
    .unwrap();
    config.existing_data_source_id = Some(source.id.clone());
    let job = JobRepo::new(&connection)
        .create(&case_id.0, "native_catalog")
        .unwrap();
    (
        Fixture {
            root,
            connection,
            case_id,
            source,
            config,
            job,
            cancel,
        },
        capture,
    )
}

fn namespace_paths(fixture: &Fixture, result: &CatalogBuildResult) -> BTreeSet<String> {
    let mut snapshot = result
        .namespace
        .as_ref()
        .unwrap()
        .open(fixture.root.path())
        .unwrap();
    let mut cursor = None;
    let mut paths = BTreeSet::new();
    loop {
        let page = snapshot.page(cursor.as_deref()).unwrap();
        assert_eq!(
            page.snapshot_id,
            result.namespace.as_ref().unwrap().snapshot_id
        );
        paths.extend(page.entries.into_iter().map(|entry| entry.path));
        match page.next_cursor {
            Some(next) => cursor = Some(next),
            None => {
                assert!(page.eof_witness.is_some());
                break;
            }
        }
    }
    paths
}

fn assert_catalog_only(fixture: &Fixture, result: &CatalogBuildResult) {
    assert!(!fixture.connection.in_transaction());
    assert_eq!(result.publication.attempt_id, fixture.job.0);
    assert_eq!(
        result.publication.batch_receipt,
        result.publication.manifest.projection_batch_digest
    );
    assert_eq!(result.publication.generation, "source.fjall");
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "ready"
    );
    let source =
        persistence_source::control::open_source_db(fixture.root.path(), &fixture.source.id)
            .unwrap();
    let graph = persistence_source::repositories::GraphRepo::new(&source)
        .get_snapshot(&fixture.case_id.0)
        .unwrap();
    assert_eq!(graph.total_nodes, 0);
    assert_eq!(graph.total_edges, 0);
    assert_eq!(
        persistence_source::repositories::ArtifactRepo::new(&source)
            .count_for_family(None)
            .unwrap(),
        0
    );
    assert_eq!(
        persistence_source::repositories::TimelineRepo::new(&source)
            .count_filtered(None, None, None)
            .unwrap(),
        0
    );
    let native = persistence_source::runtime::open_source_read_only(
        fixture.root.path(),
        &fixture.source.id.0,
    )
    .unwrap();
    for family in ["analysis_projection", "analysis_projection_state"] {
        let key = persistence_source::test_fixtures::encode_key(
            family,
            &[persistence_source::test_fixtures::KeyPart::Text(
                fixture.source.id.0.clone(),
            )],
        )
        .unwrap();
        assert!(native
            .read_envelope(
                &native.snapshot(),
                persistence_source::test_fixtures::KeyspaceName::Meta,
                &key
            )
            .unwrap()
            .is_none());
    }
    assert!(native
        .search_projection_marker(&native.snapshot(), &fixture.source.id.0)
        .unwrap()
        .is_none());
}

#[test]
fn logical_directory_publishes_a_native_namespace_without_analysis() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let result = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    assert_eq!(result.content, CatalogContent::Filesystem);
    assert!(result.counts.files > 0);
    assert_catalog_only(&fixture, &result);
    let paths = namespace_paths(&fixture, &result);
    assert!(paths
        .iter()
        .any(|path| path.ends_with("Windows/System32/config/SYSTEM")));
    let (_, revision) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    assert!(revision.logical_sha256.is_none());
    assert_eq!(
        revision.metadata_identity,
        Some(format!(
            "source-catalog:{}",
            result.publication.manifest.immutable_data_digest
        ))
    );
}

#[test]
fn explicit_raw_iso_preserves_the_committed_native_directory_oracle() {
    use source_kernel::resources::{global_pool, ResourcePool, Resources, MIB};

    let mut fixture = Fixture::new(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let capture = fixture.freeze();
    let pool = ResourcePool::new(Resources {
        bytes: 96 * MIB,
        ..global_pool().static_limits()
    });
    let result = {
        let _scope = pool.enter();
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap()
    };
    assert_eq!(pool.snapshot().0.bytes, 0);
    assert_eq!(result.capture, capture);
    assert_catalog_only(&fixture, &result);
    let paths = namespace_paths(&fixture, &result);
    for expected in [
        "README.TXT",
        "报告.TXT",
        "REPORT/SUMMARY.TXT",
        "REPORT/DATA/VALUES.BIN",
    ] {
        assert!(
            paths.iter().any(|path| path.ends_with(expected)),
            "missing oracle path {expected}: {paths:?}"
        );
    }
    let (_, revision) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    let (content, _permit) = evidence_access::source_runtime::load_registered_content(
        &fixture.connection,
        fixture.root.path(),
        &capture.source,
    )
    .unwrap();
    assert!(revision.logical_sha256.is_none());
    assert_eq!(
        revision.logical_size,
        std::fs::metadata(&fixture.source.source_path)
            .unwrap()
            .len()
    );
    assert_eq!(
        revision.metadata_identity,
        Some(content.metadata_identity())
    );
}

#[test]
fn explicit_flat_vmdk_reuses_the_native_container_and_iso_readers() {
    let mut fixture = Fixture::new(
        &fixture_path("public-medium/vmdk/medium-flat.vmdk"),
        DataSourceKind::Raw,
    );
    let capture = fixture.freeze();
    let result =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture))).unwrap();
    assert_catalog_only(&fixture, &result);
    let paths = namespace_paths(&fixture, &result);
    assert!(paths
        .iter()
        .any(|path| path.ends_with("REPORT/DATA/VALUES.BIN")));
}

#[test]
fn gzip_archive_uses_the_native_logical_archive_reader() {
    let workspace = repository().join("target/test-workspaces/native-catalog-archives");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    let path = root.path().join("evidence.txt.gz");
    let mut writer =
        flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
    writer.write_all(b"native catalog archive\n").unwrap();
    writer.finish().unwrap();
    let mut fixture = Fixture::new(&path, DataSourceKind::LogicalArchive);
    let result = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    assert_eq!(result.counts.files, 1);
    assert_eq!(result.counts.total_bytes, 23);
    assert_catalog_only(&fixture, &result);
    assert!(namespace_paths(&fixture, &result)
        .iter()
        .any(|path| path.ends_with("evidence.txt")));
}

#[test]
fn tiny_e01_remains_a_reader_fixture_without_a_supported_filesystem() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/e01/tiny.E01"),
        DataSourceKind::E01,
    );
    let capture = fixture.freeze();
    let result = build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture)));
    assert!(result.is_err());
    assert_ne!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "ready"
    );
    assert!(!fixture.connection.in_transaction());
}

#[test]
fn cancellation_before_catalog_does_not_start_a_source_generation() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    fixture.cancel.store(true, Ordering::Release);
    let error = build_native_catalog(fixture.request(fixture.observe())).unwrap_err();
    assert!(matches!(error, NativeCatalogError::Io(error)
        if error.kind() == std::io::ErrorKind::Interrupted));
    assert!(
        !persistence_source::control::source_db_path(fixture.root.path(), &fixture.source.id)
            .exists()
    );
}

#[test]
fn cross_case_frozen_capture_is_rejected_before_source_storage_changes() {
    let mut fixture = Fixture::new(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let mut capture = fixture.freeze();
    capture.source.case_id = "another-case".into();
    let error =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture))).unwrap_err();
    assert!(matches!(error, NativeCatalogError::SourceIdentity));
}

#[test]
fn stale_frozen_revision_cannot_be_replaced_by_catalog_construction() {
    let mut fixture = Fixture::new(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let capture = fixture.freeze();
    let (_, mut content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    content.acquisition_id = AcquisitionId("new-acquisition".into());
    let replacement = SourceRevisionRepo::new(&fixture.connection)
        .bind(&fixture.case_id.0, &fixture.source.id.0, &content, true)
        .unwrap();
    let error =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture))).unwrap_err();
    assert!(matches!(
        error,
        NativeCatalogError::Database(persistence_sqlite::DbError::SourceRevisionChanged)
    ));
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
            .0,
        replacement
    );
}

#[test]
fn logical_directory_frozen_policy_requires_native_observation() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let capture = SourceCaptureRef::new(
        domain::structure::SourceRevisionRef {
            case_id: fixture.case_id.0.clone(),
            source_id: fixture.source.id.0.clone(),
            revision: 1,
        },
        AcquisitionId(fixture.source.id.0.clone()),
    )
    .unwrap();
    let error =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture))).unwrap_err();
    assert!(matches!(error, NativeCatalogError::ObservationRequired));
    assert!(
        !persistence_source::control::source_db_path(fixture.root.path(), &fixture.source.id)
            .exists()
    );
}

#[test]
fn production_bootstrap_raw_capture_builds_catalog_without_rebinding_revision() {
    let (mut fixture, capture) = bootstrap_fixture(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let (_, before) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    let (content, _permit) = evidence_access::source_runtime::load_registered_content(
        &fixture.connection,
        fixture.root.path(),
        &capture.source,
    )
    .unwrap();
    assert!(before.logical_sha256.is_none());
    assert!(before.container_sha256.is_none());
    assert_eq!(before.metadata_identity, Some(content.metadata_identity()));
    let result =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap();
    assert_eq!(result.capture, capture);
    assert_catalog_only(&fixture, &result);
    let (after_capture, after) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    assert_eq!(after_capture, capture.source);
    assert_eq!(before, after);
    let bytes = serde_json::to_vec(&result).unwrap();
    assert!(bytes.len() < 16 * 1024);
}

#[test]
fn production_bootstrap_e01_capture_passes_identity_then_rejects_absent_filesystem() {
    let (mut fixture, capture) = bootstrap_fixture(
        &fixture_path("public-small/e01/tiny.E01"),
        DataSourceKind::E01,
    );
    let error = build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone())))
        .unwrap_err();
    match error {
        NativeCatalogError::NoSupportedPartitions => {}
        error => panic!("bootstrap identity did not reach native filesystem probe: {error}"),
    }
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
            .0,
        capture.source
    );
}

#[test]
fn published_catalog_query_returns_the_original_manifest_receipt_and_namespace() {
    let (mut fixture, capture) = bootstrap_fixture(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let original =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap();
    let stored = import_core::catalog::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &capture,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(stored, original);
    assert_eq!(
        serde_json::from_slice::<CatalogBuildResult>(&serde_json::to_vec(&stored).unwrap(),)
            .unwrap(),
        original
    );
    assert_eq!(
        namespace_paths(&fixture, &stored),
        namespace_paths(&fixture, &original)
    );
}

#[test]
fn published_catalog_query_validates_platform_and_all_payload_fields() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let result = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    assert_eq!(result.platform, DataSourcePlatform::Linux);
    let mut changed = result.clone();
    changed.counts.files += 1;
    assert!(import_core::catalog::validate_published_catalog_result(
        &changed,
        &fixture.connection,
        fixture.root.path(),
        &fixture.cancel,
    )
    .is_err());
    persistence_sqlite::test_fixtures::set_source_platform(
        &fixture.connection,
        &fixture.source.id,
        "windows",
    )
    .unwrap();
    assert!(import_core::catalog::validate_published_catalog_result(
        &result,
        &fixture.connection,
        fixture.root.path(),
        &fixture.cancel,
    )
    .is_err());
}

#[test]
fn prepared_catalog_handoff_recovers_through_the_typed_writer() {
    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let original = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    let control = persistence_source::control::open_registered_source_db(
        &fixture.connection,
        fixture.root.path(),
        &fixture.source.id,
    )
    .unwrap();
    persistence_source::test_fixtures::remove_native_catalog_publication_result(&control).unwrap();
    let changed = persistence_sqlite::test_fixtures::prepare_native_catalog_handoff(
        &fixture.connection,
        &fixture.source.id,
    )
    .unwrap();
    assert_eq!(changed, 1);
    assert_eq!(
        import_core::catalog::recover_catalog_handoffs(
            &fixture.connection,
            fixture.root.path(),
            &original.capture.source.case_id,
            &fixture.cancel,
        )
        .unwrap(),
        1
    );
    let stored = import_core::catalog::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &original.capture,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(stored, original);
}

#[test]
fn catalog_publication_retry_requires_the_prepared_attempt_and_exact_capture() {
    use import_core::catalog::{resume_catalog_publication, NativeCatalogError};

    let mut fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let original = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    let control = persistence_source::control::open_registered_source_db(
        &fixture.connection,
        fixture.root.path(),
        &fixture.source.id,
    )
    .unwrap();
    persistence_source::test_fixtures::remove_native_catalog_publication_result(&control).unwrap();
    drop(control);
    let job = domain::JobId(original.publication.attempt_id.clone());
    let resume = |capture: &SourceCaptureRef, job: &domain::JobId| {
        resume_catalog_publication(
            &fixture.connection,
            fixture.root.path(),
            capture,
            job,
            &fixture.cancel,
        )
    };

    assert!(matches!(
        resume(&original.capture, &job),
        Err(NativeCatalogError::CatalogResultUnavailable)
    ));
    assert_eq!(
        persistence_sqlite::test_fixtures::prepare_native_catalog_handoff(
            &fixture.connection,
            &fixture.source.id,
        )
        .unwrap(),
        1
    );
    assert!(matches!(
        resume(&original.capture, &domain::JobId("different-job".into())),
        Err(NativeCatalogError::CatalogResultChanged)
    ));
    let mut wrong_capture = original.capture.clone();
    wrong_capture.source.revision += 1;
    assert!(matches!(
        resume(&wrong_capture, &job),
        Err(NativeCatalogError::CatalogResultChanged)
    ));

    assert_eq!(resume(&original.capture, &job).unwrap(), original);
    assert_eq!(resume(&original.capture, &job).unwrap(), original);
}

#[test]
fn bootstrap_frozen_catalog_accepts_the_same_native_file_path_representation() {
    let path = fixture_path("public-medium/iso/medium.iso");
    let (mut fixture, capture) = bootstrap_fixture(&path, DataSourceKind::Raw);
    let before = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    fixture.config.source_path = path.clone();
    fixture.config.source_path_display = path.display().to_string();
    assert_eq!(
        fixture.config.source_path.canonicalize().unwrap(),
        fixture.source.source_path.canonicalize().unwrap()
    );
    let result =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap();
    assert_eq!(result.capture, capture);
    assert_catalog_only(&fixture, &result);
    assert_eq!(
        before,
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
    );
}

#[test]
fn frozen_catalog_rejects_a_different_native_file_with_identical_content() {
    let path = fixture_path("public-medium/iso/medium.iso");
    let (mut fixture, capture) = bootstrap_fixture(&path, DataSourceKind::Raw);
    let replacement = fixture.root.path().join("different-source.raw");
    std::fs::copy(&path, &replacement).unwrap();
    let before = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    fixture.config.source_path = replacement.clone();
    fixture.config.source_path_display = replacement.display().to_string();
    let error =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture))).unwrap_err();
    assert!(matches!(error, NativeCatalogError::SourceIdentity));
    assert_eq!(
        before,
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
    );
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&fixture.source.id)
            .unwrap()
            .unwrap()
            .import_state,
        "frozen"
    );
    assert!(
        persistence_sqlite::repositories::StorageControlRepo::new(&fixture.connection,)
            .find_operation(&import_core::catalog::source_import_operation_id(
                &fixture.source.id,
                &fixture.job,
            ))
            .unwrap()
            .is_none()
    );
}

#[test]
fn published_catalog_and_namespace_survive_native_postprocessing_generations() {
    use import_core::processing::ImportAnalysisMode;
    use structure_runtime::runs::execute_native_processing;
    use structure_runtime::runs::NativeProcessingKind;
    use structure_runtime::runs::NativeProcessingRequest;
    let mut fixture = Fixture::new(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let capture = fixture.freeze();
    let original =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap();
    let before_revision = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    let expected_paths = namespace_paths(&fixture, &original);
    let generation = fixture
        .root
        .path()
        .join("sources")
        .join(&fixture.source.id.0)
        .join(&original.publication.generation);
    let manifest_path = generation.join("source-generation.manifest.json");
    let manifest_bytes = std::fs::read(&manifest_path).unwrap();
    for kind in [
        NativeProcessingKind::Graph,
        NativeProcessingKind::Platform,
        NativeProcessingKind::Artifacts,
        NativeProcessingKind::Search,
        NativeProcessingKind::Timeline,
    ] {
        execute_native_processing(NativeProcessingRequest {
            case_conn: &mut fixture.connection,
            case_root: fixture.root.path(),
            capture: capture.clone(),
            scope: source_kernel::source_runtime::acquire_published_scope(
                fixture.root.path(),
                &capture.source,
            )
            .unwrap(),
            cancel: Arc::clone(&fixture.cancel),
            run_budget: source_kernel::resources::current_pool(),
            kind,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            projection_policy: Default::default(),
            max_workers: Some(1),
            read_runtime: Default::default(),
            run_id: "published-catalog-postprocessing",
            progress: None,
        })
        .unwrap();
        let result = import_core::catalog::published_catalog_result(
            &fixture.connection,
            fixture.root.path(),
            &capture,
            &fixture.cancel,
        )
        .unwrap();
        assert_eq!(result, original);
        assert_eq!(namespace_paths(&fixture, &result), expected_paths);
        assert_eq!(std::fs::read(&manifest_path).unwrap(), manifest_bytes);
    }
    let source = persistence_source::control::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &fixture.source.id,
    )
    .unwrap();
    assert_ne!(
        persistence_source::control::generation_name(&source).unwrap(),
        original.publication.generation
    );
    assert_eq!(
        before_revision,
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
    );
}
