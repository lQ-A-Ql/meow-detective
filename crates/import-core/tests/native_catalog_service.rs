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
    CaseId, DataSource, DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::{
    import_precheck::{prepare_import_source_config_with_kind, ImportSourceConfig},
    native_catalog_service::{
        build_native_catalog, CatalogBuildResult, CatalogContent, CatalogInputPolicy,
        NativeCatalogError, NativeCatalogRequest,
    },
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo, source_revision_repo::SourceRevisionRepo,
};

#[path = "support/native_catalog_cancellation.rs"]
mod cancellation;
#[path = "support/native_catalog_control.rs"]
mod control;

struct Fixture {
    root: tempfile::TempDir,
    connection: rusqlite::Connection,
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
        let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        connection
            .execute(
                "INSERT INTO cases(id,name) VALUES(?1,'Native catalog')",
                [&case_id.0],
            )
            .unwrap();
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

    fn request(&self, policy: CatalogInputPolicy) -> NativeCatalogRequest<'_> {
        NativeCatalogRequest {
            connection: &self.connection,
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

    fn freeze(&self) -> SourceCaptureRef {
        let factory = evidence_access::source_runtime::open_factory(
            &self.source.source_path,
            &self.source.kind,
        )
        .unwrap();
        let content = evidence_access::source_runtime::content::capture_factory(
            &self.source.source_path,
            &self.source.kind,
            &factory,
            &self.cancel,
        )
        .unwrap();
        let acquisition = AcquisitionId(self.source.id.0.clone());
        let revision = SourceRevisionRepo::new(&self.connection)
            .bind(
                &self.case_id.0,
                &self.source.id.0,
                &SourceRevisionContent::observed(
                    acquisition.clone(),
                    content.logical_size,
                    Some(content.metadata_identity()),
                ),
                false,
            )
            .unwrap();
        let source =
            persistence_source::control::open_source_db(self.root.path(), &self.source.id).unwrap();
        DataSourceRepo::new(&source)
            .upsert_source_local_metadata(&self.case_id, &self.source)
            .unwrap();
        evidence_access::source_runtime::content::persist_registered_content(
            &source, &revision, &content,
        )
        .unwrap();
        SourceCaptureRef::new(revision, acquisition).unwrap()
    }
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
    use structure_runtime::structure_intake_service::{
        execute_structure_intake, prepare_structure_intake, PrepareStructureIntake,
        StructureIntakeExecution,
    };

    let workspace = repository().join("target/test-workspaces/native-catalog-bootstrap");
    std::fs::create_dir_all(&workspace).unwrap();
    let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
    let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
    persistence_sqlite::runner::run_all(&connection).unwrap();
    let case_id = CaseId(uuid::Uuid::new_v4().to_string());
    connection
        .execute(
            "INSERT INTO cases(id,name) VALUES(?1,'Bootstrap to catalog')",
            [&case_id.0],
        )
        .unwrap();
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
        connection: &connection,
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
        connection: &connection,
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
    assert!(fixture.connection.is_autocommit());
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
    for table in ["graph_nodes", "graph_edges"] {
        let count: i64 = source
            .query_row(&format!("SELECT count(*) FROM {table}"), [], |row| {
                row.get(0)
            })
            .unwrap();
        assert_eq!(count, 0, "{table}");
    }
    assert_eq!(
        persistence_source::repositories::artifact_repo::ArtifactRepo::new(&source)
            .count_for_family(None)
            .unwrap(),
        0
    );
    assert_eq!(
        persistence_source::repositories::timeline_repo::TimelineRepo::new(&source)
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
        let key = persistence_source::store::test_fixtures::encode_key(
            family,
            &[persistence_source::store::test_fixtures::KeyPart::Text(
                fixture.source.id.0.clone(),
            )],
        )
        .unwrap();
        assert!(native
            .read_envelope(
                &native.snapshot(),
                persistence_source::store::test_fixtures::KeyspaceName::Meta,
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
    let fixture = Fixture::new(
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
    let fixture = Fixture::new(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let capture = fixture.freeze();
    let result =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap();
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
    let (content, _permit) = evidence_access::source_runtime::content::load_registered_content(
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
    let fixture = Fixture::new(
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
    let fixture = Fixture::new(&path, DataSourceKind::LogicalArchive);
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
    let fixture = Fixture::new(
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
    assert!(fixture.connection.is_autocommit());
}

#[test]
fn cancellation_before_catalog_does_not_start_a_source_generation() {
    let fixture = Fixture::new(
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
fn caller_write_transaction_is_rejected_before_catalog_io() {
    let fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let transaction = fixture.connection.unchecked_transaction().unwrap();
    let error = build_native_catalog(fixture.request(fixture.observe())).unwrap_err();
    assert!(matches!(error, NativeCatalogError::ActiveCaseTransaction));
    assert!(
        !persistence_source::control::source_db_path(fixture.root.path(), &fixture.source.id)
            .exists()
    );
    transaction.commit().unwrap();
}

#[test]
fn cross_case_frozen_capture_is_rejected_before_source_storage_changes() {
    let fixture = Fixture::new(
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
    let fixture = Fixture::new(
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
    let fixture = Fixture::new(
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
    let (fixture, capture) = bootstrap_fixture(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let (_, before) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &fixture.source.id.0)
        .unwrap();
    let (content, _permit) = evidence_access::source_runtime::content::load_registered_content(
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
    let (fixture, capture) = bootstrap_fixture(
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
    let (fixture, capture) = bootstrap_fixture(
        &fixture_path("public-medium/iso/medium.iso"),
        DataSourceKind::Raw,
    );
    let original =
        build_native_catalog(fixture.request(CatalogInputPolicy::Frozen(capture.clone()))).unwrap();
    let stored = import_core::native_catalog_service::published_catalog_result(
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
    let fixture = Fixture::new(
        &fixture_path("public-small/logical"),
        DataSourceKind::LogicalDirectory,
    );
    let result = build_native_catalog(fixture.request(fixture.observe())).unwrap();
    assert_eq!(result.platform, DataSourcePlatform::Linux);
    let mut changed = result.clone();
    changed.counts.files += 1;
    assert!(
        import_core::native_catalog_service::validate_published_catalog_result(
            &changed,
            &fixture.connection,
            fixture.root.path(),
            &fixture.cancel,
        )
        .is_err()
    );
    fixture
        .connection
        .execute(
            "UPDATE data_sources SET platform='windows' WHERE id=?1",
            [&fixture.source.id.0],
        )
        .unwrap();
    assert!(
        import_core::native_catalog_service::validate_published_catalog_result(
            &result,
            &fixture.connection,
            fixture.root.path(),
            &fixture.cancel,
        )
        .is_err()
    );
}

#[test]
fn prepared_catalog_handoff_recovers_through_the_typed_writer() {
    let fixture = Fixture::new(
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
    control
        .execute(
            "DELETE FROM source_meta WHERE key='native-catalog:publication-result:v1'",
            [],
        )
        .unwrap();
    let changed = fixture.connection.execute(
        "UPDATE structure_source_catalog_handoffs SET status='prepared' WHERE data_source_id=?1",
        [&fixture.source.id.0],
    ).unwrap();
    assert_eq!(changed, 1);
    assert_eq!(
        import_core::native_catalog_service::recover_catalog_handoffs(
            &fixture.connection,
            fixture.root.path(),
            &original.capture.source.case_id,
            &fixture.cancel,
        )
        .unwrap(),
        1
    );
    let stored = import_core::native_catalog_service::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &original.capture,
        &fixture.cancel,
    )
    .unwrap();
    assert_eq!(stored, original);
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
        persistence_sqlite::repositories::storage_control_repo::StorageControlRepo::new(
            &fixture.connection,
        )
        .find_operation(
            &import_core::native_catalog_service::source_import_operation_id(
                &fixture.source.id,
                &fixture.job,
            )
        )
        .unwrap()
        .is_none()
    );
}

#[test]
fn published_catalog_and_namespace_survive_native_postprocessing_generations() {
    use import_core::{
        import_analysis::ImportAnalysisMode,
        native_processing_service::{
            execute_native_processing, NativeProcessingKind, NativeProcessingRequest,
        },
    };
    let fixture = Fixture::new(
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
            case_conn: &fixture.connection,
            case_root: fixture.root.path(),
            capture: capture.clone(),
            scope: source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
                fixture.root.path(),
                &capture.source,
            )
            .unwrap(),
            cancel: Arc::clone(&fixture.cancel),
            run_budget: source_kernel::resource_budget::current_pool(),
            kind,
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            projection_policy: Default::default(),
            max_workers: Some(1),
            read_runtime: Default::default(),
            run_id: "published-catalog-postprocessing",
            progress: None,
        })
        .unwrap();
        let result = import_core::native_catalog_service::published_catalog_result(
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
        persistence_source::control::generation::generation_name(&source).unwrap(),
        original.publication.generation
    );
    assert_eq!(
        before_revision,
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case_id.0, &fixture.source.id.0)
            .unwrap()
    );
}
