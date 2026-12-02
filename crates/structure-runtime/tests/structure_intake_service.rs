use std::{
    collections::BTreeSet,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{atomic::AtomicBool, Mutex, MutexGuard},
};

use chrono::Utc;
use domain::{
    structure::{
        AcquisitionId, BootstrapLogicalIdentity, CancellationScope, ConflictReason,
        DigestVerification, MetadataFailure, ReadPriority, SourceRevisionContent,
        StructureBootstrapDefinition, StructureBootstrapReceipt, StructureBootstrapResult,
        StructureBootstrapSourceKind, StructureGoal, StructureInputRef, StructureIntakeRef,
        StructureResourcePolicy, StructureSubmission, TargetFailure, VersionSelection,
    },
    CaseId, CaseMeta, DataSourceId,
};
use persistence_sqlite::repositories::{
    case_repo::CaseRepo,
    datasource_repo::DataSourceRepo,
    source_meta_repo::SourceMetaRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_intake_repo::{StructureIntakeRepo, StructureIntakeState},
};
use sha2::{Digest, Sha256};
use structure_runtime::structure_intake_service::{
    execute_structure_intake, freeze_structure_intake, load_structure_intake_definition,
    load_structure_intake_result, prepare_structure_intake, scan_structure_intake,
    CapturedStructureIntake, PrepareStructureIntake, StructureIntakeExecution, StructureIntakeScan,
    StructureIntakeServiceError,
};

static CAPTURE_GATE: Mutex<()> = Mutex::new(());

#[test]
fn authorization_reports_busy_without_registering_or_reading_the_input() {
    let fixture = Fixture::new();
    let path = fixture.raw("busy-admission", b"authorized source bytes");
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    let pool = source_kernel::resource_budget::global_pool();
    let held = pool
        .acquire(
            source_kernel::resource_budget::Resources {
                bytes: pool.available().bytes,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let error = prepare_structure_intake(PrepareStructureIntake {
        connection: &fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &input,
        source_kind: StructureBootstrapSourceKind::RawFile,
        source_path: &path,
    })
    .unwrap_err();
    assert!(matches!(
        &error,
        StructureIntakeServiceError::Resource(source_kernel::resource_budget::ResourceError::Busy)
    ));
    let response = transport::CommandError::from_typed_service_error(
        structure_runtime::structure_import_service::StructureImportError::from(error),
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

#[path = "structure_intake_service/observations.rs"]
mod observations;
#[path = "structure_intake_service/virtual_images.rs"]
mod virtual_images;

struct Fixture {
    connection: rusqlite::Connection,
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
        let connection = persistence_sqlite::open_or_create(&root.path().join("app.db")).unwrap();
        persistence_sqlite::runner::run_all(&connection).unwrap();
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
        &self,
        submission: &StructureSubmission,
        input: &StructureIntakeRef,
        kind: StructureBootstrapSourceKind,
        path: &Path,
    ) -> StructureBootstrapDefinition {
        prepare_structure_intake(PrepareStructureIntake {
            connection: &self.connection,
            active_case_id: &self.case_id,
            submission,
            input,
            source_kind: kind,
            source_path: path,
        })
        .unwrap()
    }

    fn execution<'a>(
        &'a self,
        definition: &'a StructureBootstrapDefinition,
        owner_id: &'a str,
        cancel: &'a AtomicBool,
    ) -> StructureIntakeExecution<'a> {
        StructureIntakeExecution {
            connection: &self.connection,
            case_root: self.root.path(),
            active_case_id: &self.case_id,
            definition,
            owner_id,
            cancel,
            content_workers: 1,
        }
    }

    fn capture(
        &self,
        definition: &StructureBootstrapDefinition,
        owner: &str,
    ) -> CapturedStructureIntake {
        match scan_structure_intake(self.execution(definition, owner, &AtomicBool::new(false)))
            .unwrap()
        {
            StructureIntakeScan::Captured(captured) => *captured,
            StructureIntakeScan::Complete(_) => panic!("input did not produce captured bytes"),
        }
    }
}

fn receipt(result: StructureBootstrapResult) -> StructureBootstrapReceipt {
    match result {
        StructureBootstrapResult::Frozen { receipt } => *receipt,
        StructureBootstrapResult::Observed { .. } => panic!("input was observed"),
        StructureBootstrapResult::Failed { failure, .. } => {
            panic!("input capture failed: {failure:?}")
        }
    }
}

fn assert_failure(result: StructureBootstrapResult, expected: TargetFailure) {
    match result {
        StructureBootstrapResult::Failed { failure, .. } => assert_eq!(failure, expected),
        StructureBootstrapResult::Frozen { .. } | StructureBootstrapResult::Observed { .. } => {
            panic!("failed input was published")
        }
    }
}

#[test]
fn prepare_persists_immutable_authorization_without_registering_a_capture() {
    let fixture = Fixture::new();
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
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &definition,
    )
    .unwrap()
    .is_none());
    let mut changed_submission = submission.clone();
    changed_submission.resource_policy.cpu += 1;
    assert!(prepare_structure_intake(PrepareStructureIntake {
        connection: &fixture.connection,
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
fn raw_freeze_persists_real_revision_manifest_receipt_and_no_catalog() {
    let fixture = Fixture::new();
    let bytes = (0..2 * 1024 * 1024 + 17)
        .map(|index| (index % 251) as u8)
        .collect::<Vec<_>>();
    let path = fixture.raw("multichunk", &bytes);
    let before = hex::encode(Sha256::digest(std::fs::read(&path).unwrap()));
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
    assert!(result.capture.source.revision > 0);
    assert_eq!(result.logical.logical_size, bytes.len() as u64);
    assert_eq!(result.logical.logical_sha256, before);
    assert_eq!(
        result.logical.verified_ranges.covered_bytes(),
        bytes.len() as u64
    );
    assert!(result.logical.verified_ranges.is_full());
    assert_eq!(result.physical.members.len(), 1);
    assert_eq!(result.physical.members[0].sha256, before);
    let (reference, revision) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(reference, result.capture.source);
    assert_eq!(revision.acquisition_id, input.acquisition_id);
    assert_eq!(revision.logical_sha256_status, DigestVerification::Verified);
    assert_eq!(revision.container_sha256.as_deref(), Some(before.as_str()));
    let control = source_kernel::source_db::open_registered_source_db_read_only(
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
        .read("structure-bootstrap:receipt:v1")
        .unwrap()
        .unwrap();
    assert_eq!(
        serde_json::from_str::<StructureBootstrapReceipt>(&stored_receipt).unwrap(),
        result,
    );
    let (binding, manifest) =
        persistence_source::detail::read_physical_content(&control, &result.capture.source)
            .unwrap();
    assert_eq!(
        binding.manifest_sha256,
        result.physical.content_manifest_sha256
    );
    let content: evidence_access::source_runtime::content::SourceContent =
        serde_json::from_slice(&manifest).unwrap();
    assert_eq!(content.chunk_sha256.len(), 3);
    assert_eq!(content.logical_sha256, before);
    assert_eq!(
        persistence_source::repositories::file_repo::FileRepo::new(&control)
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
    assert_eq!(
        hex::encode(Sha256::digest(std::fs::read(&path).unwrap())),
        before
    );
    let mut altered = result.clone();
    altered.logical = BootstrapLogicalIdentity {
        logical_size: 1,
        logical_sha256: before,
        verified_ranges: domain::structure::ByteRangeSet::full(1).unwrap(),
    };
    assert!(serde_json::from_str::<StructureBootstrapReceipt>(
        &serde_json::to_string(&altered).unwrap(),
    )
    .is_err());
}

#[test]
fn committed_e01_fixture_freezes_logical_bytes_and_physical_container_separately() {
    let fixture = Fixture::new();
    let source = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let path = fixture.root.path().join("capture.E01");
    std::fs::copy(&source, &path).unwrap();
    let physical = hex::encode(Sha256::digest(std::fs::read(&source).unwrap()));
    let mut reader = image_e01::E01Reader::open(&path).unwrap();
    let mut expected = Vec::new();
    reader.read_to_end(&mut expected).unwrap();
    assert_eq!(&expected[..12], b"FWB-TINY-E01");
    assert_eq!(expected.len(), 4096);
    drop(reader);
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
    assert_eq!(
        result.logical.logical_sha256,
        hex::encode(Sha256::digest(&expected))
    );
    assert_eq!(result.physical.members[0].sha256, physical);
    assert_ne!(result.logical.logical_sha256, physical);
    assert_eq!(
        result.physical.members[0].byte_length,
        std::fs::metadata(&path).unwrap().len()
    );
    let (_, revision) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    assert_eq!(
        revision.container_sha256.as_deref(),
        Some(physical.as_str())
    );
    assert_eq!(
        hex::encode(Sha256::digest(std::fs::read(&source).unwrap())),
        physical
    );
}

#[test]
fn completed_bootstrap_reopens_and_remains_historical_after_input_changes() {
    let fixture = Fixture::new();
    let path = fixture.raw("history", b"historical input content");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let expected = execute_structure_intake(fixture.execution(
        &definition,
        "history-owner",
        &AtomicBool::new(false),
    ))
    .unwrap();
    assert_eq!(
        execute_structure_intake(fixture.execution(
            &definition,
            "history-owner",
            &AtomicBool::new(false)
        ),)
        .unwrap(),
        expected
    );
    std::fs::remove_file(&path).unwrap();
    let reopened = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    assert_eq!(
        load_structure_intake_definition(&reopened, &fixture.case_id, &input.ticket_id).unwrap(),
        definition,
    );
    assert_eq!(
        load_structure_intake_result(
            &reopened,
            fixture.root.path(),
            &fixture.case_id,
            &definition
        )
        .unwrap()
        .unwrap(),
        expected,
    );
    let json = serde_json::to_string(&expected).unwrap();
    assert_eq!(
        serde_json::from_str::<StructureBootstrapResult>(&json).unwrap(),
        expected
    );
}

#[test]
fn one_failed_ticket_preserves_success_of_an_independent_input() {
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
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
fn input_changed_after_scan_cannot_publish_capture_or_receipt() {
    let fixture = Fixture::new();
    let path = fixture.raw("between-phases", b"bytes before scan");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let captured = fixture.capture(&definition, "phase-owner");
    assert!(fixture.connection.is_autocommit());
    let second = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    second
        .execute(
            "UPDATE cases SET notes='independent write after scan' WHERE id=?1",
            [&fixture.case_id.0],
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
    let control = source_kernel::source_db::open_registered_source_db_read_only(
        &fixture.connection,
        fixture.root.path(),
        &DataSourceId(input.source_id.clone()),
    )
    .unwrap();
    assert!(SourceMetaRepo::new(&control)
        .read("structure-bootstrap:receipt:v1")
        .unwrap()
        .is_none());
}

#[test]
fn pending_scan_recovers_with_the_same_owner_and_rejects_another_owner() {
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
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
            &fixture.connection,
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
    let fixture = Fixture::new();
    let path = fixture.raw("file-input", b"ordinary file");
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    for kind in [
        StructureBootstrapSourceKind::LocalDisk,
        StructureBootstrapSourceKind::LogicalDirectory,
    ] {
        assert!(matches!(prepare_structure_intake(PrepareStructureIntake {
            connection: &fixture.connection,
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
    let fixture = Fixture::new();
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
    let mut execution = fixture.execution(&definition, "case-owner", &cancel);
    execution.case_root = fixture.root.path().parent().unwrap();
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
    let fixture = Fixture::new();
    let path = fixture.raw("transaction", b"input transaction boundary");
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    let definition = fixture.prepare(
        &submission,
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let transaction = fixture.connection.unchecked_transaction().unwrap();
    assert!(matches!(
        execute_structure_intake(fixture.execution(
            &definition,
            "transaction-owner",
            &AtomicBool::new(false)
        ),),
        Err(StructureIntakeServiceError::ActiveTransaction)
    ));
    assert!(matches!(
        prepare_structure_intake(PrepareStructureIntake {
            connection: &fixture.connection,
            active_case_id: &fixture.case_id,
            submission: &submission,
            input: &input,
            source_kind: StructureBootstrapSourceKind::RawFile,
            source_path: &path,
        }),
        Err(StructureIntakeServiceError::ActiveTransaction)
    ));
    transaction.commit().unwrap();
}

#[test]
fn empty_raw_capture_records_exact_zero_length_verification() {
    let fixture = Fixture::new();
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
    assert_eq!(result.logical.logical_size, 0);
    assert_eq!(result.logical.verified_ranges.covered_bytes(), 0);
    assert_eq!(
        result.logical.logical_sha256,
        hex::encode(Sha256::digest(b""))
    );
    assert_eq!(result.physical.members[0].byte_length, 0);
    result.validate().unwrap();
}

#[test]
fn truncated_committed_e01_fixture_has_a_precise_corrupt_result() {
    let fixture = Fixture::new();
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
fn cancellation_after_real_scan_does_not_publish_a_capture() {
    let fixture = Fixture::new();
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
    let fixture = Fixture::new();
    let path = fixture.raw("reopen-staged", b"staged original bytes");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    drop(fixture.capture(&definition, "reopen-owner"));
    let reopened = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    assert!(load_structure_intake_result(
        &reopened,
        fixture.root.path(),
        &fixture.case_id,
        &definition,
    )
    .unwrap()
    .is_none());
    let result = receipt(
        execute_structure_intake(StructureIntakeExecution {
            connection: &reopened,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            definition: &definition,
            owner_id: "reopen-owner",
            cancel: &AtomicBool::new(false),
            content_workers: 1,
        })
        .unwrap(),
    );
    assert_eq!(result.capture.source.revision, 1);
    assert_eq!(
        result.logical.logical_sha256,
        hex::encode(Sha256::digest(std::fs::read(path).unwrap()))
    );
}
