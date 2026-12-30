use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::Write,
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{
        AcquisitionId, ReadPriority, SourceCaptureRef, StructureBootstrapDefinition,
        StructureBootstrapResult, StructureBootstrapSourceKind, StructureGoal,
        StructureImportAnalysisMode, StructureImportOptions, StructureInputRef, StructureIntakeRef,
        StructureResourcePolicy, StructureSourceImportOptions, StructureSubmission,
        VersionSelection,
    },
    CaseId, DataSourceKind, DataSourcePlatform,
};
use import_core::catalog::build_native_catalog;
use import_core::catalog::CatalogBuildResult;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogRequest;
use import_core::pipeline::prepare_import_source_config_with_kind;
use persistence_source::repositories::SourceMetaRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use structure_runtime::intake::begin_structure_intake_observation;
use structure_runtime::intake::complete_structure_intake_observation;
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::intake::StructureIntakeExecution;
use structure_runtime::intake::StructureIntakeObservation;
use structure_runtime::intake::StructureIntakeServiceError;

#[path = "structure_intake_native_observations/nested.rs"]
mod nested;
#[path = "structure_intake_native_observations/run_inputs.rs"]
mod run_inputs;

struct Fixture {
    root: tempfile::TempDir,
    connection: CaseWriteSession,
    case: CaseId,
    cancel: Arc<AtomicBool>,
    submissions: RefCell<BTreeMap<String, StructureSubmission>>,
}

impl Fixture {
    fn new() -> Self {
        let workspace = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-workspaces/structure-intake-observations");
        std::fs::create_dir_all(&workspace).unwrap();
        let root = tempfile::Builder::new().tempdir_in(workspace).unwrap();
        let connection = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        connection.run_migrations().unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        persistence_sqlite::test_fixtures::insert_case(
            &connection,
            &case.0,
            "Native authorized observations",
        )
        .unwrap();
        Self {
            root,
            connection,
            case,
            cancel: Arc::new(AtomicBool::new(false)),
            submissions: RefCell::new(BTreeMap::new()),
        }
    }

    fn prepare(
        &mut self,
        path: &Path,
        kind: StructureBootstrapSourceKind,
        platform: DataSourcePlatform,
    ) -> StructureBootstrapDefinition {
        let input = StructureIntakeRef {
            case_id: self.case.0.clone(),
            ticket_id: uuid::Uuid::new_v4().to_string(),
            source_id: uuid::Uuid::new_v4().to_string(),
            acquisition_id: AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap(),
        };
        self.prepare_input(path, kind, platform, input)
    }

    fn prepare_input(
        &mut self,
        path: &Path,
        kind: StructureBootstrapSourceKind,
        platform: DataSourcePlatform,
        input: StructureIntakeRef,
    ) -> StructureBootstrapDefinition {
        let profile = if kind == StructureBootstrapSourceKind::NestedRange {
            DataSourceRepo::new(&self.connection)
                .find_storage(&domain::DataSourceId(input.source_id.clone()))
                .unwrap()
                .unwrap()
                .profile
        } else {
            None
        };
        let submission = StructureSubmission {
            case_id: self.case.0.clone(),
            inputs: vec![StructureInputRef::Intake {
                intake: input.clone(),
            }],
            targets: vec![],
            version_selection: VersionSelection::Current,
            goals: BTreeSet::from([StructureGoal::Inventory]),
            analysis_profiles: BTreeSet::new(),
            resource_policy: StructureResourcePolicy {
                bytes: 128 * 1024 * 1024,
                readers: 2,
                handles: 4,
                cpu: 1,
                io_domains: 1,
                priority: ReadPriority::Normal,
                deadline_unix_ms: None,
                active_work_items: 16,
                page_rows: 128,
                page_bytes: 1024 * 1024,
            },
            adapter_hints: BTreeSet::new(),
            import_options: Some(StructureImportOptions {
                sources: vec![StructureSourceImportOptions {
                    source_id: input.source_id.clone(),
                    source_kind: kind.data_source_kind(),
                    platform,
                    profile,
                    import_set: None,
                }],
                analysis_mode: StructureImportAnalysisMode::MetadataOnly,
                max_import_workers: Some(1),
                max_analysis_workers: Some(1),
            }),
        };
        let definition = prepare_structure_intake(PrepareStructureIntake {
            connection: &mut self.connection,
            active_case_id: &self.case,
            submission: &submission,
            input: &input,
            source_kind: kind,
            source_path: path,
        })
        .unwrap();
        self.submissions
            .borrow_mut()
            .insert(input.ticket_id, submission);
        definition
    }

    fn execution<'a>(
        &'a mut self,
        definition: &'a StructureBootstrapDefinition,
    ) -> StructureIntakeExecution<'a> {
        StructureIntakeExecution {
            connection: &mut self.connection,
            case_root: self.root.path(),
            active_case_id: &self.case,
            definition,
            owner_id: "native-observation-owner",
            cancel: &self.cancel,
            deadline_unix_ms: None,
            validate_publication: None,
        }
    }

    fn catalog(&mut self, observed: &StructureIntakeObservation) -> CatalogBuildResult {
        let source = observed.source();
        let platform = if source.kind == DataSourceKind::AndroidSparse {
            DataSourcePlatform::Android
        } else {
            DataSourcePlatform::Linux
        };
        let mut config = if source.kind == DataSourceKind::NestedRange {
            import_core::pipeline::ImportSourceConfig::for_nested_range(source, platform)
        } else {
            prepare_import_source_config_with_kind(
                source.source_path.to_str().unwrap(),
                platform,
                None,
                Some(source.kind.clone()),
            )
            .unwrap()
        };
        config.profile = DataSourceRepo::new(&self.connection)
            .find_storage(&source.id)
            .unwrap()
            .unwrap()
            .profile;
        config.existing_data_source_id = Some(source.id.clone());
        let job = JobRepo::new(&self.connection)
            .create(&self.case.0, "authorized-catalog")
            .unwrap();
        let cancel = Arc::clone(&self.cancel);
        let validate = |connection: &persistence_sqlite::CaseWriteTx<'_>| {
            observed
                .validate_publication(connection.read(), &cancel)
                .map_err(|_| import_core::catalog::CatalogPublicationError::SourceChanged)
        };
        build_native_catalog(NativeCatalogRequest {
            connection: &mut self.connection,
            case_id: &self.case,
            case_root: self.root.path(),
            source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(observed.acquisition_id().clone()),
            cancel: &self.cancel,
            deadline_unix_ms: None,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: Some(&validate),
        })
        .unwrap()
    }

    fn complete(
        &mut self,
        definition: &StructureBootstrapDefinition,
    ) -> (StructureBootstrapResult, CatalogBuildResult) {
        let observation = begin_structure_intake_observation(self.execution(definition)).unwrap();
        let catalog = self.catalog(&observation);
        let result = complete_structure_intake_observation(
            self.execution(definition),
            observation,
            &catalog.capture,
        )
        .unwrap();
        (result, catalog)
    }
}

fn assert_native_observation(
    fixture: &Fixture,
    definition: &StructureBootstrapDefinition,
    result: &StructureBootstrapResult,
    catalog: &CatalogBuildResult,
) {
    let StructureBootstrapResult::Observed { receipt } = result else {
        panic!("native input was not observed")
    };
    assert_eq!(&receipt.capture, &catalog.capture);
    assert_eq!(result.capture(), Some(&catalog.capture));
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
    let (reference, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case.0, &definition.input.source_id)
        .unwrap();
    assert_eq!(reference, catalog.capture.source);
    assert_eq!(content, receipt.content);
    assert_eq!(
        StructureIntakeRepo::new(&fixture.connection)
            .find(&fixture.case.0, &definition.input.ticket_id)
            .unwrap()
            .unwrap()
            .state,
        StructureIntakeState::Observed,
    );
    let control = persistence_source::control::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &observed_id(result),
    )
    .unwrap();
    assert!(SourceMetaRepo::new(&control)
        .read("structure-bootstrap:receipt:v1")
        .unwrap()
        .is_none());
    assert_eq!(
        serde_json::from_str::<domain::structure::StructureBootstrapObservationReceipt>(
            &SourceMetaRepo::new(&control)
                .read("structure-bootstrap:observation-receipt:v1")
                .unwrap()
                .unwrap(),
        )
        .unwrap(),
        **receipt,
    );
    let intakes = StructureIntakeRepo::new(&fixture.connection);
    intakes
        .observe(
            &fixture.case.0,
            &definition.input.ticket_id,
            receipt.owner_id.as_str(),
            &receipt.capture,
        )
        .unwrap();
    assert!(intakes
        .freeze(
            &fixture.case.0,
            &definition.input.ticket_id,
            receipt.owner_id.as_str(),
            &receipt.capture,
        )
        .is_err());
}

fn observed_id(result: &StructureBootstrapResult) -> domain::DataSourceId {
    domain::DataSourceId(result.capture().unwrap().source.source_id.clone())
}

#[test]
fn directory_intake_uses_the_native_catalog_capture_and_reopens_its_exact_historical_receipt() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("logical-source");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("evidence.txt"), b"native directory observation").unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let (result, catalog) = fixture.complete(&definition);
    assert_native_observation(&fixture, &definition, &result, &catalog);
    assert_eq!(catalog.counts.files, 1);
    assert_eq!(catalog.counts.total_bytes, 28);
    std::fs::remove_file(path.join("evidence.txt")).unwrap();
    std::fs::remove_dir(&path).unwrap();
    assert_eq!(
        execute_structure_intake(fixture.execution(&definition)).unwrap(),
        result,
    );
}

#[test]
fn logical_archive_intake_observes_extracted_metadata_without_claiming_a_container_digest() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("evidence.txt.gz");
    let mut encoder =
        flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
    encoder.write_all(b"archive observation\n").unwrap();
    encoder.finish().unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalArchive,
        DataSourcePlatform::Linux,
    );
    let (result, catalog) = fixture.complete(&definition);
    assert_native_observation(&fixture, &definition, &result, &catalog);
    let StructureBootstrapResult::Observed { receipt } = result else {
        unreachable!()
    };
    assert_eq!(receipt.content.logical_size, 20);
    assert_eq!(catalog.counts.files, 1);
    assert_eq!(
        receipt.content.metadata_identity,
        Some(format!(
            "source-catalog:{}",
            catalog.publication.manifest.immutable_data_digest,
        ))
    );
}

#[test]
fn android_sparse_intake_reuses_native_sparse_and_ext4_readers_with_recorded_metadata() {
    use source_kernel::resources::{global_pool, ResourcePool, Resources, MIB};

    let mut fixture = Fixture::new();
    let logical = testing::builders::minimal_ext4_image();
    let path = fixture.root.path().join("system.sparse");
    write_sparse(&path, &logical);
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::AndroidSparse,
        DataSourcePlatform::Android,
    );
    let pool = ResourcePool::new(Resources {
        bytes: 96 * MIB,
        ..global_pool().static_limits()
    });
    let (result, catalog) = {
        let _resources = pool.enter();
        fixture.complete(&definition)
    };
    assert_eq!(pool.snapshot().0.bytes, 0);
    assert_native_observation(&fixture, &definition, &result, &catalog);
    let StructureBootstrapResult::Observed { receipt } = result else {
        unreachable!()
    };
    assert_eq!(receipt.content.logical_size, logical.len() as u64);
    assert!(receipt
        .content
        .metadata_identity
        .unwrap()
        .starts_with("metadata-blake3-v3:"));
    assert!(catalog.counts.files > 0);
    assert_sparse_digest_capture_is_invalidated(&mut fixture, &path, &logical, &receipt.capture);
}

fn assert_sparse_digest_capture_is_invalidated(
    fixture: &mut Fixture,
    path: &Path,
    logical: &[u8],
    capture: &SourceCaptureRef,
) {
    use domain::evidence_task::{DigestAlgorithm, DigestScope};
    use evidence_access::digest_service::{
        calculate_evidence_digest_with_scope, DigestExecution, DigestServiceError, DigestTarget,
    };
    use persistence_sqlite::repositories::EvidenceDigestRepo;

    let calculate = |fixture: &mut Fixture, scope| {
        let read_scope = source_kernel::source_runtime::acquire_published_scope(
            fixture.root.path(),
            &capture.source,
        )
        .unwrap();
        calculate_evidence_digest_with_scope(
            &mut fixture.connection,
            fixture.root.path(),
            &fixture.case,
            scope,
            DigestAlgorithm::Sha256,
            DigestTarget {
                data_source_id: Some(&capture.source.source_id),
                file_id: None,
                partition_index: None,
            },
            DigestExecution {
                cancelled: &AtomicBool::new(false),
                progress: &|_, _| {},
            },
            &read_scope,
        )
    };
    let scopes = [
        DigestScope::ContainerFile,
        DigestScope::ContainerSet,
        DigestScope::LogicalDisk,
    ];
    for scope in scopes {
        calculate(fixture, scope).unwrap();
    }
    let saved = EvidenceDigestRepo::new(&fixture.connection)
        .list(&fixture.case.0, &capture.source.source_id, None, None)
        .unwrap();
    assert_eq!(saved.len(), 3);
    let assertion_count = |fixture: &Fixture| {
        persistence_sqlite::test_fixtures::explicit_digest_assertion_count(
            &fixture.connection,
            &fixture.case,
        )
        .unwrap()
    };
    assert_eq!(assertion_count(fixture), 3);
    let original = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case.0, &capture.source.source_id)
        .unwrap();
    assert_eq!(original.0, capture.source);
    let before = std::fs::metadata(path).unwrap();
    let modified = before.modified().unwrap();
    let mut changed = logical.to_vec();
    *changed.last_mut().unwrap() ^= 1;
    write_sparse(path, &changed);
    File::options()
        .write(true)
        .open(path)
        .unwrap()
        .set_times(std::fs::FileTimes::new().set_modified(modified))
        .unwrap();
    let after = std::fs::metadata(path).unwrap();
    assert_eq!(after.len(), before.len());
    assert_eq!(after.modified().unwrap(), modified);
    let mut reader = image_android::AndroidSparseReader::open(path).unwrap();
    let mut byte = [0];
    assert_eq!(
        reader
            .read_range(changed.len() as u64 - 1, &mut byte)
            .unwrap(),
        1
    );
    assert_eq!(byte[0], *changed.last().unwrap());
    drop(reader);
    for scope in scopes {
        assert!(matches!(
            calculate(fixture, scope),
            Err(DigestServiceError::EvidenceChanged)
        ));
    }
    assert_eq!(assertion_count(fixture), 3);
    assert_eq!(
        EvidenceDigestRepo::new(&fixture.connection)
            .list(&fixture.case.0, &capture.source.source_id, None, None)
            .unwrap(),
        saved
    );
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&fixture.case.0, &capture.source.source_id)
            .unwrap(),
        original
    );
}

#[test]
fn an_observation_cannot_complete_from_a_capture_before_native_catalog_publication() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("unpublished-directory");
    std::fs::create_dir(&path).unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let observation = begin_structure_intake_observation(fixture.execution(&definition)).unwrap();
    let capture = SourceCaptureRef::new(
        domain::structure::SourceRevisionRef {
            case_id: fixture.case.0.clone(),
            source_id: definition.input.source_id.clone(),
            revision: 1,
        },
        definition.input.acquisition_id.clone(),
    )
    .unwrap();
    assert!(complete_structure_intake_observation(
        fixture.execution(&definition),
        observation,
        &capture,
    )
    .is_err());
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case.0, &definition.input.source_id)
        .is_err());
}

#[test]
fn source_changes_after_native_catalog_publication_cannot_complete_the_intake() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("changing.txt.gz");
    let mut encoder =
        flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
    encoder.write_all(b"source before publication").unwrap();
    encoder.finish().unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalArchive,
        DataSourcePlatform::Linux,
    );
    let observation = begin_structure_intake_observation(fixture.execution(&definition)).unwrap();
    let catalog = fixture.catalog(&observation);
    std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap()
        .write_all(b"changed")
        .unwrap();
    assert!(matches!(
        complete_structure_intake_observation(
            fixture.execution(&definition),
            observation,
            &catalog.capture,
        ),
        Err(StructureIntakeServiceError::Input(
            domain::structure::TargetFailure::Conflicted { .. }
        ))
    ));
}

fn write_sparse(path: &Path, logical: &[u8]) {
    assert_eq!(logical.len() % 4096, 0);
    let blocks = u32::try_from(logical.len() / 4096).unwrap();
    let mut file = File::create(path).unwrap();
    for field in [
        image_android::SPARSE_MAGIC.to_le_bytes().to_vec(),
        1u16.to_le_bytes().to_vec(),
        0u16.to_le_bytes().to_vec(),
        28u16.to_le_bytes().to_vec(),
        12u16.to_le_bytes().to_vec(),
        4096u32.to_le_bytes().to_vec(),
        blocks.to_le_bytes().to_vec(),
        1u32.to_le_bytes().to_vec(),
        0u32.to_le_bytes().to_vec(),
        image_android::SPARSE_RAW_CHUNK.to_le_bytes().to_vec(),
        0u16.to_le_bytes().to_vec(),
        blocks.to_le_bytes().to_vec(),
        u32::try_from(12 + logical.len())
            .unwrap()
            .to_le_bytes()
            .to_vec(),
    ] {
        file.write_all(&field).unwrap();
    }
    file.write_all(logical).unwrap();
}
