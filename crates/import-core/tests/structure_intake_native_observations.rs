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
use import_core::{
    import_precheck::prepare_import_source_config_with_kind,
    native_catalog_service::{
        build_native_catalog, CatalogBuildResult, CatalogInputPolicy, NativeCatalogRequest,
    },
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, job_repo::JobRepo, source_meta_repo::SourceMetaRepo,
    source_revision_repo::SourceRevisionRepo, structure_intake_repo::StructureIntakeRepo,
    structure_intake_repo::StructureIntakeState,
};
use structure_runtime::structure_intake_service::{
    begin_structure_intake_observation, complete_structure_intake_observation,
    load_structure_intake_result, prepare_structure_intake, PrepareStructureIntake,
    StructureIntakeExecution, StructureIntakeObservation, StructureIntakeServiceError,
};

#[path = "structure_intake_native_observations/nested.rs"]
mod nested;
#[path = "structure_intake_native_observations/run_inputs.rs"]
mod run_inputs;

struct Fixture {
    root: tempfile::TempDir,
    connection: rusqlite::Connection,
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
        let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
        let case = CaseId(uuid::Uuid::new_v4().to_string());
        connection
            .execute(
                "INSERT INTO cases(id,name) VALUES(?1,'Native authorized observations')",
                [&case.0],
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
        &self,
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
        &self,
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
            connection: &self.connection,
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
        &'a self,
        definition: &'a StructureBootstrapDefinition,
    ) -> StructureIntakeExecution<'a> {
        StructureIntakeExecution {
            connection: &self.connection,
            case_root: self.root.path(),
            active_case_id: &self.case,
            definition,
            owner_id: "native-observation-owner",
            cancel: &self.cancel,
            content_workers: 1,
        }
    }

    fn catalog(&self, observed: &StructureIntakeObservation) -> CatalogBuildResult {
        let source = observed.source();
        let platform = if source.kind == DataSourceKind::AndroidSparse {
            DataSourcePlatform::Android
        } else {
            DataSourcePlatform::Linux
        };
        let mut config = if source.kind == DataSourceKind::NestedRange {
            import_core::import_precheck::ImportSourceConfig::for_nested_range(source, platform)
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
        let validate = |connection: &rusqlite::Connection| {
            observed
                .validate_publication(connection, &self.cancel)
                .map_err(transport::CommandError::from_service_error)
        };
        build_native_catalog(NativeCatalogRequest {
            connection: &self.connection,
            case_id: &self.case,
            case_root: self.root.path(),
            source,
            job_id: &job,
            import_config: config,
            input_policy: CatalogInputPolicy::Observe(observed.acquisition_id().clone()),
            cancel: &self.cancel,
            max_workers: Some(1),
            event_sink: None,
            profiler: None,
            validate_publication: Some(&validate),
        })
        .unwrap()
    }

    fn complete(
        &self,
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
    let control = source_kernel::source_db::open_registered_source_db_read_only(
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
    let fixture = Fixture::new();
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
        load_structure_intake_result(
            &fixture.connection,
            fixture.root.path(),
            &fixture.case,
            &definition,
        )
        .unwrap(),
        Some(result),
    );
}

#[test]
fn logical_archive_intake_observes_extracted_metadata_without_claiming_a_container_digest() {
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
    let logical = testing::builders::ext4::minimal_ext4_image();
    let path = fixture.root.path().join("system.sparse");
    write_sparse(&path, &logical);
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::AndroidSparse,
        DataSourcePlatform::Android,
    );
    let (result, catalog) = fixture.complete(&definition);
    assert_native_observation(&fixture, &definition, &result, &catalog);
    let StructureBootstrapResult::Observed { receipt } = result else {
        unreachable!()
    };
    assert_eq!(receipt.content.logical_size, logical.len() as u64);
    assert!(receipt
        .content
        .metadata_identity
        .unwrap()
        .starts_with("metadata-v1:"));
    assert!(catalog.counts.files > 0);
}

#[test]
fn an_observation_cannot_complete_from_a_capture_before_native_catalog_publication() {
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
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
