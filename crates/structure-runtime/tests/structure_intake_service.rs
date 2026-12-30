use persistence_source::repositories::SourceMetaRepo;
use std::{
    collections::BTreeSet,
    fs::FileTimes,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Mutex, MutexGuard},
};

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, CancellationScope, ConflictReason, DigestVerification, MetadataFailure,
        ReadPriority, RevisionConsistency, SourceRevisionContent, StructureBootstrapDefinition,
        StructureBootstrapObservationReceipt, StructureBootstrapResult,
        StructureBootstrapSourceKind, StructureGoal, StructureInputRef, StructureIntakeRef,
        StructureResourcePolicy, StructureSubmission, TargetFailure, VersionSelection,
    },
    CaseId, CaseMeta, DataSourceId, DataSourceKind,
};
use persistence_sqlite::repositories::CaseRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::freeze_structure_intake;
use structure_runtime::intake::load_structure_intake_definition;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::scan_structure_intake;
use structure_runtime::intake::CapturedStructureIntake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::intake::StructureIntakeExecution;
use structure_runtime::intake::StructureIntakeScan;
use structure_runtime::intake::StructureIntakeServiceError;

static CAPTURE_GATE: Mutex<()> = Mutex::new(());

fn load_structure_intake_result(
    connection: &mut persistence_sqlite::CaseWriteSession,
    case_root: &Path,
    active_case_id: &CaseId,
    definition: &StructureBootstrapDefinition,
) -> Result<Option<StructureBootstrapResult>, StructureIntakeServiceError> {
    definition.validate()?;
    if definition.input.case_id != active_case_id.0 {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    if load_structure_intake_definition(connection, active_case_id, &definition.input.ticket_id)?
        != *definition
    {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    let stored = StructureIntakeRepo::new(&*connection)
        .find(&definition.input.case_id, &definition.input.ticket_id)?
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    if stored.state == StructureIntakeState::Pending {
        return Ok(None);
    }
    execute_structure_intake(StructureIntakeExecution {
        connection,
        case_root,
        active_case_id,
        definition,
        owner_id: stored
            .owner_id
            .as_deref()
            .ok_or(StructureIntakeServiceError::IncompleteResult)?,
        cancel: &AtomicBool::new(false),
        deadline_unix_ms: None,
        validate_publication: None,
    })
    .map(Some)
}

#[test]
fn authorization_reports_busy_without_registering_or_reading_the_input() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("busy-admission", b"authorized source bytes");
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    let pool = source_kernel::resources::global_pool();
    let held = pool
        .try_acquire(
            source_kernel::resources::Resources {
                bytes: pool.available().bytes,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let error = prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &input,
        source_kind: StructureBootstrapSourceKind::RawFile,
        source_path: &path,
    })
    .unwrap_err();
    assert!(matches!(
        &error,
        StructureIntakeServiceError::Resource(source_kernel::resources::ResourceError::Busy)
    ));
    let response = transport::CommandError::from_typed_service_error(
        structure_runtime::intake::StructureImportError::from(error),
    );
    assert_eq!(response.code, "RESOURCE_BUSY");
    assert_eq!(response.category, "io");
    assert_eq!(response.recoverable, Some(true));
    assert!(StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .is_none());
    drop(held);
}

#[path = "structure_intake_service/acceptance.rs"]
mod acceptance;
#[path = "structure_intake_service/change_identity.rs"]
mod change_identity;
#[path = "structure_intake_service/observations.rs"]
mod observations;
#[path = "structure_intake_service/virtual_images.rs"]
mod virtual_images;

struct Fixture {
    connection: persistence_sqlite::CaseWriteSession,
    root: tempfile::TempDir,
    case_id: CaseId,
    _capture_gate: MutexGuard<'static, ()>,
}

impl Fixture {
    fn new() -> Self {
        let gate = CAPTURE_GATE.lock().unwrap();
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-structure-intake-service");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let connection =
            persistence_sqlite::CaseWriteSession::open_or_create(&root.path().join("app.db"))
                .unwrap();
        connection.run_migrations().unwrap();
        let case_id = CaseId(uuid::Uuid::new_v4().to_string());
        CaseRepo::new(&connection)
            .create(&CaseMeta {
                id: case_id.clone(),
                name: "Structure input capture".into(),
                number: None,
                examiner: None,
                notes: None,
                created_at: Utc::now(),
                updated_at: Utc::now(),
            })
            .unwrap();
        Self {
            connection,
            root,
            case_id,
            _capture_gate: gate,
        }
    }

    fn input(&self) -> StructureIntakeRef {
        StructureIntakeRef {
            case_id: self.case_id.0.clone(),
            ticket_id: uuid::Uuid::new_v4().to_string(),
            source_id: uuid::Uuid::new_v4().to_string(),
            acquisition_id: AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap(),
        }
    }

    fn submission(&self, inputs: &[StructureIntakeRef]) -> StructureSubmission {
        StructureSubmission {
            case_id: self.case_id.0.clone(),
            inputs: inputs
                .iter()
                .cloned()
                .map(|intake| StructureInputRef::Intake { intake })
                .collect(),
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
            import_options: None,
        }
    }

    fn raw(&self, name: &str, bytes: &[u8]) -> PathBuf {
        let path = self.root.path().join(format!("{name}.raw"));
        std::fs::write(&path, bytes).unwrap();
        path
    }

    fn prepare(
        &mut self,
        submission: &StructureSubmission,
        input: &StructureIntakeRef,
        kind: StructureBootstrapSourceKind,
        path: &Path,
    ) -> StructureBootstrapDefinition {
        prepare_structure_intake(PrepareStructureIntake {
            connection: &mut self.connection,
            active_case_id: &self.case_id,
            submission,
            input,
            source_kind: kind,
            source_path: path,
        })
        .unwrap()
    }

    fn execution<'a>(
        &'a mut self,
        definition: &'a StructureBootstrapDefinition,
        owner_id: &'a str,
        cancel: &'a AtomicBool,
    ) -> StructureIntakeExecution<'a> {
        StructureIntakeExecution {
            connection: &mut self.connection,
            case_root: self.root.path(),
            active_case_id: &self.case_id,
            definition,
            owner_id,
            cancel,
            deadline_unix_ms: None,
            validate_publication: None,
        }
    }

    fn capture(
        &mut self,
        definition: &StructureBootstrapDefinition,
        owner: &str,
    ) -> CapturedStructureIntake {
        match scan_structure_intake(self.execution(definition, owner, &AtomicBool::new(false)))
            .unwrap()
        {
            StructureIntakeScan::Captured(captured) => *captured,
            StructureIntakeScan::Complete(_) => panic!("input did not stage observation metadata"),
        }
    }
}

fn receipt(result: StructureBootstrapResult) -> StructureBootstrapObservationReceipt {
    if let StructureBootstrapResult::Failed { failure, .. } = &result {
        panic!("input observation failed: {failure:?}");
    }
    if let StructureBootstrapResult::Observed { receipt } = result {
        receipt.validate().unwrap();
        *receipt
    } else {
        panic!("input did not publish an observation receipt")
    }
}

fn assert_failure(result: StructureBootstrapResult, expected: TargetFailure) {
    if let StructureBootstrapResult::Failed { failure, .. } = result {
        assert_eq!(failure, expected);
    } else {
        panic!("failed input was published");
    }
}

fn assert_metadata_only_content(content: &SourceRevisionContent) {
    let metadata_identity = content
        .metadata_identity
        .as_deref()
        .expect("physical observation metadata identity");
    assert!(metadata_identity.starts_with("metadata-blake3-v3:"));
    assert_eq!(
        content.metadata_identity_status,
        DigestVerification::Recorded
    );
    assert!(content.logical_sha256.is_none());
    assert_eq!(content.logical_sha256_status, DigestVerification::Missing);
    assert!(content.container_sha256.is_none());
    assert_eq!(content.container_sha256_status, DigestVerification::Missing);
    assert_eq!(content.consistency, RevisionConsistency::Partial);
}

fn native_range(path: &Path, kind: &DataSourceKind, offset: u64, length: usize) -> Vec<u8> {
    let cancel = AtomicBool::new(false);
    let factory =
        evidence_access::source_runtime::open_factory_with_cancel(path, kind, &cancel).unwrap();
    let mut reader = factory.open_reader_with_cancel(&cancel).unwrap();
    reader.seek(SeekFrom::Start(offset)).unwrap();
    let mut bytes = vec![0; length];
    reader.read_exact(&mut bytes).unwrap();
    bytes
}

#[test]
fn prepare_persists_immutable_authorization_without_registering_a_capture() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    let path = fixture.raw("authorized", b"input authorization");
    let definition = fixture.prepare(
        &submission,
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    assert_eq!(definition.request_sha256, submission.fingerprint().unwrap());
    assert_eq!(
        definition,
        fixture.prepare(
            &submission,
            &input,
            StructureBootstrapSourceKind::RawFile,
            &path
        )
    );
    let stored = StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, StructureIntakeState::Pending);
    assert!(stored.capture.is_none());
    assert!(stored.owner_id.is_none());
    let locator: serde_json::Value = serde_json::from_str(&stored.locator_json).unwrap();
    assert_eq!(
        PathBuf::from(locator["sourcePath"].as_str().unwrap()),
        path.canonicalize().unwrap()
    );
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId(input.source_id.clone()))
        .unwrap()
        .is_none());
    assert!(load_structure_intake_result(
        &mut fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &definition,
    )
    .unwrap()
    .is_none());
    let mut changed_submission = submission.clone();
    changed_submission.resource_policy.cpu += 1;
    assert!(prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &changed_submission,
        input: &input,
        source_kind: StructureBootstrapSourceKind::RawFile,
        source_path: &path,
    })
    .is_err());
    let mut changed_definition = definition.clone();
    changed_definition.input.acquisition_id = AcquisitionId::new("another-acquisition").unwrap();
    assert!(matches!(
        execute_structure_intake(fixture.execution(
            &changed_definition,
            "owner",
            &AtomicBool::new(false)
        ),),
        Err(StructureIntakeServiceError::InvalidAuthorization)
    ));
}

#[test]
fn raw_observation_persists_metadata_receipt_and_native_bytes() {
    let mut fixture = Fixture::new();
    let bytes = (0..2 * 1024 * 1024 + 17)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    let path = fixture.raw("multichunk", &bytes);
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "raw-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    result.validate().unwrap();
    assert_eq!(result.definition, definition);
    assert!(result.capture.source.revision > 0);
    assert_eq!(result.capture.source.case_id, input.case_id);
    assert_eq!(result.capture.source.source_id, input.source_id);
    assert_eq!(result.capture.acquisition_id, input.acquisition_id);
    assert_eq!(result.content.acquisition_id, input.acquisition_id);
    assert_eq!(result.content.logical_size, bytes.len() as u64);
    assert_eq!(result.owner_id, "raw-owner");
    assert_metadata_only_content(&result.content);
    let metadata_identity = result.content.metadata_identity.clone().unwrap();
    let sources = DataSourceRepo::new(&fixture.connection);
    let source_id = DataSourceId(input.source_id.clone());
    assert_eq!(sources.case_id(&source_id).unwrap(), fixture.case_id);
    assert_eq!(
        sources.source_evidence_size(&source_id).unwrap(),
        Some(bytes.len() as u64)
    );
    assert_eq!(
        sources.source_kind(&source_id).unwrap(),
        DataSourceKind::Raw
    );
    assert_eq!(
        PathBuf::from(sources.source_path(&source_id).unwrap()),
        path.canonicalize().unwrap()
    );
    let registered = sources
        .find_by_case(&fixture.case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == source_id)
        .unwrap();
    assert_eq!(
        registered.provenance.canonical_source_path,
        Some(path.canonicalize().unwrap())
    );
    assert_eq!(registered.provenance.reader_kind.as_deref(), Some("raw"));
    assert_eq!(
        registered.provenance.provenance_status,
        domain::DataSourceProvenanceStatus::Recorded
    );
    let (reference, revision) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(reference, result.capture.source);
    assert_eq!(revision, result.content);
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &DataSourceId(input.source_id.clone()),
    )
    .unwrap();
    let definition_json = SourceMetaRepo::new(&control)
        .read("structure-bootstrap:definition:v1")
        .unwrap()
        .unwrap();
    let stored_definition: serde_json::Value = serde_json::from_str(&definition_json).unwrap();
    assert_eq!(
        stored_definition["locator"]["definition"],
        serde_json::to_value(&definition).unwrap(),
    );
    let stored_receipt = SourceMetaRepo::new(&control)
        .read("structure-bootstrap:observation-receipt:v1")
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<StructureBootstrapObservationReceipt>(&stored_receipt).unwrap(),
        result,
    );
    assert!(SourceMetaRepo::new(&control)
        .read("structure-bootstrap:receipt:v1")
        .unwrap()
        .is_none());
    let locator: serde_json::Value = serde_json::from_str(
        &StructureIntakeRepo::new(&fixture.connection)
            .find(&input.case_id, &input.ticket_id)
            .unwrap()
            .unwrap()
            .locator_json,
    )
    .unwrap();
    let mut snapshot_paths = locator["snapshot"]
        .as_array()
        .unwrap()
        .iter()
        .map(|entry| PathBuf::from(entry[0].as_str().unwrap()))
        .collect::<Vec<_>>();
    snapshot_paths.sort();
    let physical =
        persistence_source::repositories::read_physical_content(&control, &result.capture.source)
            .unwrap();
    let binding = physical.binding;
    let manifest = physical.manifest;
    let mut backing_paths = binding.backing_paths.clone();
    backing_paths.sort();
    assert_eq!(backing_paths, snapshot_paths);
    assert_eq!(binding.logical_size, bytes.len() as u64);
    assert_eq!(binding.metadata_identity, metadata_identity);
    let content: evidence_access::source_runtime::SourceContent =
        serde_json::from_slice(&manifest).unwrap();
    assert_eq!(content.logical_size, bytes.len() as u64);
    assert_eq!(content.metadata_identity(), metadata_identity);
    assert_eq!(
        persistence_source::repositories::FileRepo::new(&control)
            .count_all()
            .unwrap(),
        0
    );
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&DataSourceId(input.source_id.clone()))
            .unwrap()
            .unwrap()
            .import_state,
        "frozen"
    );
    let stored = StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, StructureIntakeState::Observed);
    assert_eq!(stored.owner_id.as_deref(), Some(result.owner_id.as_str()));
    assert_eq!(
        native_range(&path, &DataSourceKind::Raw, 0, bytes.len()),
        bytes
    );
    let mut altered = result.clone();
    altered.content.logical_size += 1;
    assert!(
        serde_json::from_str::<StructureBootstrapObservationReceipt>(
            &serde_json::to_string(&altered).unwrap(),
        )
        .is_err()
    );
}

#[test]
fn committed_e01_observation_preserves_native_logical_bytes() {
    let mut fixture = Fixture::new();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let path = fixture.root.path().join("capture.E01");
    std::fs::copy(&source, &path).unwrap();
    let expected = native_range(&source, &DataSourceKind::E01, 0, 4096);
    assert_eq!(&expected[..12], b"FWB-TINY-E01");
    assert_eq!(expected.len(), 4096);
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::E01File,
        &path,
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "e01-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_metadata_only_content(&result.content);
    assert_eq!(result.content.logical_size, expected.len() as u64);
    assert_eq!(
        native_range(&path, &DataSourceKind::E01, 0, expected.len()),
        expected
    );
    assert_ne!(
        result.content.logical_size,
        std::fs::metadata(&path).unwrap().len()
    );
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .source_evidence_size(&DataSourceId(input.source_id.clone()))
            .unwrap(),
        Some(std::fs::metadata(&path).unwrap().len())
    );
    let (_, revision) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(revision, result.content);
    assert!(revision.logical_sha256.is_none());
    assert!(revision.container_sha256.is_none());
}

#[test]
fn completed_bootstrap_reopens_and_remains_historical_after_input_changes() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("history", b"historical input content");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let expected = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "history-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_eq!(
        receipt(
            execute_structure_intake(fixture.execution(
                &definition,
                "history-owner",
                &AtomicBool::new(false)
            ),)
            .unwrap()
        ),
        expected
    );
    std::fs::remove_file(&path).unwrap();
    let mut reopened =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    assert_eq!(
        load_structure_intake_definition(&reopened, &fixture.case_id, &input.ticket_id).unwrap(),
        definition,
    );
    assert_eq!(
        receipt(
            load_structure_intake_result(
                &mut reopened,
                fixture.root.path(),
                &fixture.case_id,
                &definition
            )
            .unwrap()
            .unwrap()
        ),
        expected,
    );
    let json = serde_json::to_string(&expected).unwrap();
    assert_eq!(
        serde_json::from_str::<StructureBootstrapObservationReceipt>(&json).unwrap(),
        expected
    );
}

#[test]
fn one_failed_ticket_preserves_success_of_an_independent_input() {
    let mut fixture = Fixture::new();
    let failed = fixture.input();
    let healthy = fixture.input();
    let submission = fixture.submission(&[failed.clone(), healthy.clone()]);
    let missing = fixture.raw("missing", b"unavailable input");
    let good_path = fixture.raw("healthy", b"independent input");
    let failed_definition = fixture.prepare(
        &submission,
        &failed,
        StructureBootstrapSourceKind::RawFile,
        &missing,
    );
    let healthy_definition = fixture.prepare(
        &submission,
        &healthy,
        StructureBootstrapSourceKind::RawFile,
        &good_path,
    );
    std::fs::remove_file(&missing).unwrap();
    assert_failure(
        execute_structure_intake(fixture.execution(
            &failed_definition,
            "owner-failed",
            &AtomicBool::new(false),
        ))
        .unwrap(),
        TargetFailure::IoUnavailable,
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &healthy_definition,
            "owner-healthy",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_eq!(result.capture.source.source_id, healthy.source_id);
    assert_eq!(
        StructureIntakeRepo::new(&fixture.connection)
            .find(&failed.case_id, &failed.ticket_id)
            .unwrap()
            .unwrap()
            .state,
        StructureIntakeState::Failed,
    );
}

#[test]
fn input_changed_after_authorization_records_conflict_before_reading() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("changed", b"authorized content");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    std::fs::write(&path, b"changed evidence and changed length").unwrap();
    assert_failure(
        execute_structure_intake(fixture.execution(
            &definition,
            "change-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
}

#[test]
fn same_size_replacement_with_preserved_mtime_is_rejected_before_source_registration() {
    let mut fixture = Fixture::new();
    let original = b"original bytes";
    let replacement = b"changed bytes!";
    assert_eq!(original.len(), replacement.len());
    let path = fixture.raw("metadata-boundary", original);
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let original_times = std::fs::metadata(&path).unwrap();
    let modified = original_times.modified().unwrap();
    std::fs::write(&path, replacement).unwrap();
    let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
    file.set_times(FileTimes::new().set_modified(modified))
        .unwrap();
    drop(file);

    assert_failure(
        execute_structure_intake(fixture.execution(
            &definition,
            "metadata-boundary-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId(input.source_id.clone()))
        .unwrap()
        .is_none());
}

#[test]
fn input_changed_after_scan_cannot_publish_observation_receipt() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("between-phases", b"bytes before scan");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "phase-owner");
    assert!(!fixture.connection.in_transaction());
    let second =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    persistence_sqlite::test_fixtures::set_case_notes(
        &second,
        &fixture.case_id.0,
        "independent write after scan",
    )
    .unwrap();
    let mut file = std::fs::OpenOptions::new()
        .append(true)
        .open(&path)
        .unwrap();
    file.write_all(b" changed").unwrap();
    file.sync_all().unwrap();
    drop(file);
    assert_failure(
        freeze_structure_intake(
            fixture.execution(&definition, "phase-owner", &AtomicBool::new(false)),
            captured,
        )
        .unwrap(),
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &DataSourceId(input.source_id.clone()),
    )
    .unwrap();
    assert!(SourceMetaRepo::new(&control)
        .read("structure-bootstrap:receipt:v1")
        .unwrap()
        .is_none());
    assert!(SourceMetaRepo::new(&control)
        .read("structure-bootstrap:observation-receipt:v1")
        .unwrap()
        .is_none());
}

#[test]
fn pending_scan_recovers_with_the_same_owner_and_rejects_another_owner() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("recoverable", b"recoverable input capture");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "original-owner");
    assert!(matches!(
        freeze_structure_intake(
            fixture.execution(&definition, "different-owner", &AtomicBool::new(false)),
            captured,
        ),
        Err(StructureIntakeServiceError::InvalidAuthorization)
    ));
    assert!(matches!(
        execute_structure_intake(fixture.execution(
            &definition,
            "different-owner",
            &AtomicBool::new(false)
        ),),
        Err(StructureIntakeServiceError::LostOwner)
    ));
    let recovered = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "original-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_eq!(recovered.owner_id, "original-owner");
}

#[test]
fn revision_changed_after_scan_is_rejected_without_overwriting_the_current_revision() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("revision-change", b"registered bytes");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "revision-owner");
    let changed = SourceRevisionRepo::new(&fixture.connection)
        .bind(
            &input.case_id,
            &input.source_id,
            &SourceRevisionContent::observed(
                input.acquisition_id.clone(),
                std::fs::metadata(&path).unwrap().len(),
                None,
            ),
            true,
        )
        .unwrap();
    assert_failure(
        freeze_structure_intake(
            fixture.execution(&definition, "revision-owner", &AtomicBool::new(false)),
            captured,
        )
        .unwrap(),
        TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        },
    );
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&input.case_id, &input.source_id)
            .unwrap()
            .0,
        changed,
    );
}

#[test]
fn cancellation_persists_without_reading_or_registering_a_source() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("cancelled", b"cancelled input");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let expected = TargetFailure::Cancelled {
        scope: CancellationScope::Source,
    };
    assert_failure(
        execute_structure_intake(fixture.execution(
            &definition,
            "cancel-owner",
            &AtomicBool::new(true),
        ))
        .unwrap(),
        expected.clone(),
    );
    let stored = StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, StructureIntakeState::Failed);
    assert_eq!(stored.failure, Some(expected));
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId(input.source_id.clone()),)
        .unwrap()
        .is_none());
}

#[test]
fn an_existing_terminal_failure_cannot_be_replaced_by_a_successful_scan() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("terminal", b"terminal proof");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "terminal-owner");
    let failure = TargetFailure::Cancelled {
        scope: CancellationScope::Source,
    };
    StructureIntakeRepo::new(&fixture.connection)
        .fail(&input.case_id, &input.ticket_id, "terminal-owner", &failure)
        .unwrap();
    assert!(matches!(
        freeze_structure_intake(
            fixture.execution(&definition, "terminal-owner", &AtomicBool::new(false)),
            captured,
        ),
        Err(StructureIntakeServiceError::LostOwner)
    ));
    assert_failure(
        load_structure_intake_result(
            &mut fixture.connection,
            fixture.root.path(),
            &fixture.case_id,
            &definition,
        )
        .unwrap()
        .unwrap(),
        failure,
    );
}

#[test]
fn local_disk_and_directory_reject_an_ordinary_file_without_issuing_tickets() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("file-input", b"ordinary file");
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    for kind in [
        StructureBootstrapSourceKind::LocalDisk,
        StructureBootstrapSourceKind::LogicalDirectory,
    ] {
        assert!(matches!(prepare_structure_intake(PrepareStructureIntake {
            connection: &mut fixture.connection,
            active_case_id: &fixture.case_id,
            submission: &submission,
            input: &input,
            source_kind: kind,
            source_path: &path,
        }), Err(StructureIntakeServiceError::UnsupportedSource { kind: actual }) if actual == kind));
    }
    assert!(StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .is_none());
}

#[test]
fn active_case_and_case_directory_are_verified_before_claiming_a_ticket() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("case-scope", b"case-bound input");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let cancel = AtomicBool::new(false);
    let other_case = CaseId("another-active-case".into());
    let mut execution = fixture.execution(&definition, "case-owner", &cancel);
    execution.active_case_id = &other_case;
    assert!(matches!(
        execute_structure_intake(execution),
        Err(StructureIntakeServiceError::CaseMismatch)
    ));
    let other_root = fixture.root.path().parent().unwrap().to_path_buf();
    let mut execution = fixture.execution(&definition, "case-owner", &cancel);
    execution.case_root = &other_root;
    assert!(matches!(
        execute_structure_intake(execution),
        Err(StructureIntakeServiceError::CaseDirectoryMismatch)
    ));
    assert!(StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap()
        .owner_id
        .is_none());
}

#[test]
fn explicit_write_transactions_are_rejected_by_prepare_and_scan() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("transaction", b"input transaction boundary");
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    let definition = fixture.prepare(
        &submission,
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let case_root = fixture.root.path().to_path_buf();
    let case_id = fixture.case_id.clone();
    let cancel = AtomicBool::new(false);
    persistence_sqlite::test_fixtures::with_active_case_transaction(
        &mut fixture.connection,
        |connection| {
            assert!(matches!(
                execute_structure_intake(StructureIntakeExecution {
                    connection: &mut *connection,
                    case_root: &case_root,
                    active_case_id: &case_id,
                    definition: &definition,
                    owner_id: "transaction-owner",
                    cancel: &cancel,
                    deadline_unix_ms: None,
                    validate_publication: None,
                }),
                Err(StructureIntakeServiceError::ActiveTransaction)
            ));
            assert!(matches!(
                prepare_structure_intake(PrepareStructureIntake {
                    connection: &mut *connection,
                    active_case_id: &case_id,
                    submission: &submission,
                    input: &input,
                    source_kind: StructureBootstrapSourceKind::RawFile,
                    source_path: &path,
                }),
                Err(StructureIntakeServiceError::ActiveTransaction)
            ));
            Ok::<(), persistence_sqlite::DbError>(())
        },
    )
    .unwrap();
    assert!(!fixture.connection.in_transaction());
}

#[test]
fn empty_raw_observation_records_metadata_without_contents_digest() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("empty", b"");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "empty-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_eq!(result.content.logical_size, 0);
    assert_metadata_only_content(&result.content);
    assert_eq!(
        native_range(&path, &DataSourceKind::Raw, 0, 0),
        Vec::<u8>::new()
    );
    result.validate().unwrap();
}

#[test]
fn truncated_committed_e01_fixture_has_a_precise_corrupt_result() {
    let mut fixture = Fixture::new();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let path = fixture.root.path().join("truncated.E01");
    std::fs::copy(source, &path).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(5)
        .unwrap();
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::E01File,
        &path,
    );
    assert_failure(
        execute_structure_intake(fixture.execution(
            &definition,
            "truncated-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
        TargetFailure::CorruptMetadata {
            reason: MetadataFailure::Truncated,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
}

#[test]
fn cancellation_after_metadata_scan_does_not_publish_a_capture() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("cancel-after-scan", b"cancel after actual reads");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "cancel-after-scan-owner");
    assert_failure(
        freeze_structure_intake(
            fixture.execution(
                &definition,
                "cancel-after-scan-owner",
                &AtomicBool::new(true),
            ),
            captured,
        )
        .unwrap(),
        TargetFailure::Cancelled {
            scope: CancellationScope::Source,
        },
    );
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
}

#[test]
fn staged_capture_recovers_after_case_database_is_reopened() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("reopen-staged", b"staged original bytes");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    drop(fixture.capture(&definition, "reopen-owner"));
    let mut reopened =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    assert!(load_structure_intake_result(
        &mut reopened,
        fixture.root.path(),
        &fixture.case_id,
        &definition,
    )
    .unwrap()
    .is_none());
    let result = receipt(
        execute_structure_intake(StructureIntakeExecution {
            connection: &mut reopened,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            definition: &definition,
            owner_id: "reopen-owner",
            cancel: &AtomicBool::new(false),
            deadline_unix_ms: None,
            validate_publication: None,
        })
        .unwrap(),
    );
    assert_eq!(result.capture.source.revision, 1);
    assert_metadata_only_content(&result.content);
    assert_eq!(
        native_range(&path, &DataSourceKind::Raw, 0, 17),
        b"staged original b"
    );
}
