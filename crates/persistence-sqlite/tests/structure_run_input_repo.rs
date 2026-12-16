use std::{collections::BTreeSet, io::Read, path::PathBuf, time::SystemTime};

use chrono::Utc;
use domain::{
    structure::{
        canonical_identity_digest, AcquisitionId, ActivityState, BootstrapActivityDefinition,
        BootstrapLogicalIdentity, BootstrapPhysicalIdentity, BootstrapPhysicalMember, ByteRangeSet,
        CancellationScope, DigestVerification, ReadPriority, RunKey, RunOwner, RunRequestEnvelope,
        RunState, SourceCaptureRef, SourceRevisionContent, StructureBootstrapDefinition,
        StructureBootstrapReceipt, StructureBootstrapResult, StructureBootstrapSourceKind,
        StructureGoal, StructureInputRef, StructureIntakeRef, StructureResourcePolicy,
        StructureStage, StructureSubmission, TargetFailure, VersionSelection,
        STRUCTURE_BOOTSTRAP_SCHEMA,
    },
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_source::{
    repositories::source_meta_repo::SourceMetaRepo, SourceReadSession, SourceWriteSession,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_activity_repo::StructureActivityRepo,
    structure_intake_repo::{StructureIntakeRecord, StructureIntakeRepo},
    structure_run_input_repo::{
        RunInputPageRequest, RunInputSourceReceipt, StructureRunInputError, StructureRunInputRepo,
    },
    structure_run_repo::{
        RunActivityUpdate, RunEvent, RunPageRequest, RunRegistration, StructureRunRepo,
    },
};
use persistence_sqlite::{
    test_fixtures::{self, structure::receipt as receipt_fixtures},
    CaseWriteAccess, CaseWriteSession, DbError, DbResult,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

struct Fixture {
    connection: CaseWriteSession,
    root: tempfile::TempDir,
    owner: RunOwner,
    definitions: Vec<BootstrapActivityDefinition>,
}

impl Fixture {
    fn new(count: usize) -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-structure-run-inputs");
        std::fs::create_dir_all(&parent).unwrap();
        let root = tempfile::tempdir_in(parent).unwrap();
        let connection = CaseWriteSession::open_or_create(&root.path().join("app.db")).unwrap();
        connection.run_migrations().unwrap();
        let owner = RunOwner {
            key: RunKey {
                case_id: uuid::Uuid::new_v4().to_string(),
                run_id: uuid::Uuid::new_v4().to_string(),
            },
            attempt_id: uuid::Uuid::new_v4().to_string(),
            owner_id: uuid::Uuid::new_v4().to_string(),
        };
        test_fixtures::insert_case(&connection, &owner.key.case_id, "Bootstrap run inputs")
            .unwrap();
        let inputs = (0..count)
            .map(|_| StructureIntakeRef {
                case_id: owner.key.case_id.clone(),
                ticket_id: uuid::Uuid::new_v4().to_string(),
                source_id: uuid::Uuid::new_v4().to_string(),
                acquisition_id: AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap(),
            })
            .collect::<Vec<_>>();
        let submission = submission(&owner.key.case_id, &inputs);
        let digest = submission.fingerprint().unwrap();
        let definitions = inputs
            .iter()
            .map(|input| {
                BootstrapActivityDefinition::new(
                    StructureBootstrapDefinition {
                        schema_version: STRUCTURE_BOOTSTRAP_SCHEMA,
                        input: input.clone(),
                        request_sha256: digest.clone(),
                        source_kind: StructureBootstrapSourceKind::RawFile,
                    },
                    "1",
                    "bootstrap-policy-v1",
                    BTreeSet::new(),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        for definition in &definitions {
            let path = root
                .path()
                .join(format!("{}.raw", definition.bootstrap.input.source_id));
            std::fs::write(&path, b"physical bytes for an authorized raw input").unwrap();
            StructureIntakeRepo::new(&connection)
                .insert_pending(
                    &StructureIntakeRecord::pending(
                        definition.bootstrap.input.clone(),
                        digest.clone(),
                        serde_json::json!({
                            "definition": definition.bootstrap,
                            "sourcePath": path.canonicalize().unwrap(),
                        })
                        .to_string(),
                    )
                    .unwrap(),
                )
                .unwrap();
        }
        let runs = StructureRunRepo::new(&connection);
        runs.create(&RunRegistration {
            owner: owner.clone(),
            client_request_key: uuid::Uuid::new_v4().to_string(),
            request: RunRequestEnvelope::from_json(
                "structure-submission-v1",
                digest,
                &serde_json::to_string(&submission).unwrap(),
            )
            .unwrap(),
            engine_version: "structure-runtime-v1".into(),
            policy_version: "bootstrap-policy-v1".into(),
            job_id: None,
        })
        .unwrap();
        runs.transition(&owner, RunState::Queued, RunState::Running)
            .unwrap();
        runs.register_bootstrap_activities(&owner, &definitions)
            .unwrap();
        Self {
            connection,
            root,
            owner,
            definitions,
        }
    }

    fn freeze(&self, index: usize) -> StructureBootstrapResult {
        let definition = &self.definitions[index].bootstrap;
        let input = &definition.input;
        let path = self.root.path().join(format!("{}.raw", input.source_id));
        let mut file = std::fs::File::open(&path).unwrap();
        let mut bytes = Vec::new();
        file.read_to_end(&mut bytes).unwrap();
        let logical_digest = hex::encode(Sha256::digest(&bytes));
        let metadata = file.metadata().unwrap();
        let metadata_identity = metadata_identity(&path.canonicalize().unwrap(), &metadata);
        let source = DataSource {
            id: DataSourceId(input.source_id.clone()),
            name: "Authorized raw bytes".into(),
            kind: DataSourceKind::Raw,
            source_path: path.canonicalize().unwrap(),
            imported_at: Utc::now(),
            provenance: DataSourceProvenance::unknown(),
        };
        DataSourceRepo::new(&self.connection)
            .insert_with_storage(
                &CaseId(input.case_id.clone()),
                &source,
                &persistence_source::control::source_storage(&source.id.0, None, None),
            )
            .unwrap();
        let mut content = SourceRevisionContent::captured(
            input.acquisition_id.clone(),
            bytes.len() as u64,
            Some(metadata_identity.clone()),
            logical_digest.clone(),
        );
        content.container_sha256 = Some(logical_digest.clone());
        content.container_sha256_status = DigestVerification::Verified;
        let reference = SourceRevisionRepo::new(&self.connection)
            .bind(&input.case_id, &input.source_id, &content, false)
            .unwrap();
        let capture = SourceCaptureRef::new(reference, input.acquisition_id.clone()).unwrap();
        let manifest = RawManifest {
            source_path: source.source_path.to_str().unwrap(),
            source_kind: DataSourceKind::Raw,
            logical_size: bytes.len() as u64,
            logical_sha256: logical_digest.clone(),
            chunk_bytes: 1024 * 1024,
            chunk_sha256: bytes
                .chunks(1024 * 1024)
                .map(|chunk| hex::encode(Sha256::digest(chunk)))
                .collect(),
        };
        let receipt = StructureBootstrapReceipt::new(
            definition.clone(),
            capture.clone(),
            self.owner.owner_id.clone(),
            BootstrapLogicalIdentity {
                logical_size: bytes.len() as u64,
                logical_sha256: logical_digest.clone(),
                verified_ranges: ByteRangeSet::full(bytes.len() as u64).unwrap(),
            },
            BootstrapPhysicalIdentity {
                metadata_identity,
                content_manifest_sha256: hex::encode(Sha256::digest(
                    serde_json::to_vec(&manifest).unwrap(),
                )),
                members: vec![BootstrapPhysicalMember {
                    member_index: 0,
                    byte_length: metadata.len(),
                    sha256: logical_digest,
                }],
            },
        )
        .unwrap();
        let source_dir = self.root.path().join("sources").join(&input.source_id);
        std::fs::create_dir_all(&source_dir).unwrap();
        let control =
            SourceWriteSession::open_at_path(&source_dir.join("source.db"), &input.source_id)
                .unwrap();
        SourceMetaRepo::new(&control)
            .write(
                "structure-bootstrap:receipt:v1",
                &serde_json::to_string(&receipt).unwrap(),
            )
            .unwrap();
        let intakes = StructureIntakeRepo::new(&self.connection);
        assert!(intakes
            .claim(&input.case_id, &input.ticket_id, &self.owner.owner_id)
            .unwrap());
        intakes
            .freeze(
                &input.case_id,
                &input.ticket_id,
                &self.owner.owner_id,
                &capture,
            )
            .unwrap();
        StructureBootstrapResult::Frozen {
            receipt: Box::new(receipt),
        }
    }

    fn fail(&self, index: usize, failure: TargetFailure) -> StructureBootstrapResult {
        let definition = self.definitions[index].bootstrap.clone();
        let input = &definition.input;
        if failure == TargetFailure::IoUnavailable {
            let path = self.root.path().join(format!("{}.raw", input.source_id));
            std::fs::remove_file(&path).unwrap();
            assert_eq!(
                std::fs::File::open(&path).unwrap_err().kind(),
                std::io::ErrorKind::NotFound
            );
        }
        let intakes = StructureIntakeRepo::new(&self.connection);
        assert!(intakes
            .claim(&input.case_id, &input.ticket_id, &self.owner.owner_id)
            .unwrap());
        intakes
            .fail(
                &input.case_id,
                &input.ticket_id,
                &self.owner.owner_id,
                &failure,
            )
            .unwrap();
        StructureBootstrapResult::Failed {
            definition,
            failure,
        }
    }

    fn record(&mut self, index: usize, result: &StructureBootstrapResult) {
        let definition = &self.definitions[index];
        ready_for_terminal(&self.connection, &self.owner, definition, result);
        let original_receipt = original_source_receipt(self.root.path(), result);
        self.connection
            .with_immediate_tx(|tx| -> DbResult<()> {
                complete_activity(tx, &self.owner, definition, result);
                assert!(StructureRunInputRepo::new(tx)
                    .insert_in_transaction(
                        &self.owner,
                        definition,
                        result,
                        original_receipt.as_ref()
                    )
                    .unwrap());
                Ok(())
            })
            .unwrap();
    }
}

fn original_source_receipt(
    root: &std::path::Path,
    result: &StructureBootstrapResult,
) -> Option<RunInputSourceReceipt> {
    let key = match result {
        StructureBootstrapResult::Frozen { .. } => "structure-bootstrap:receipt:v1",
        StructureBootstrapResult::Observed { .. } => "structure-bootstrap:observation-receipt:v1",
        StructureBootstrapResult::Failed { .. } => return None,
    };
    let source_id = &result.definition().input.source_id;
    let control =
        SourceReadSession::open_at_path(&root.join("sources").join(source_id).join("source.db"))
            .unwrap();
    let receipt_json = SourceMetaRepo::new(&control).read(key).unwrap().unwrap();
    Some(RunInputSourceReceipt {
        source_id: source_id.clone(),
        receipt_json,
    })
}

fn submission(case_id: &str, inputs: &[StructureIntakeRef]) -> StructureSubmission {
    StructureSubmission {
        case_id: case_id.into(),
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
            readers: 1,
            handles: 2,
            cpu: 1,
            io_domains: 1,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 32,
            page_rows: 128,
            page_bytes: 4096,
        },
        adapter_hints: BTreeSet::new(),
        import_options: None,
    }
}

fn ready_for_terminal(
    connection: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    definition: &BootstrapActivityDefinition,
    result: &StructureBootstrapResult,
) {
    let work_key = definition.key().unwrap();
    if result.capture().is_some() {
        for (expected, next) in [
            (ActivityState::Pending, ActivityState::Ready),
            (ActivityState::Ready, ActivityState::Admitted),
            (ActivityState::Admitted, ActivityState::Running),
        ] {
            StructureRunRepo::new(connection)
                .transition_activity(
                    owner,
                    RunActivityUpdate {
                        work_key: &work_key,
                        expected,
                        next,
                        receipt: None,
                        failure: None,
                    },
                )
                .unwrap();
        }
    }
}

fn complete_activity(
    connection: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    definition: &BootstrapActivityDefinition,
    result: &StructureBootstrapResult,
) {
    let work_key = definition.key().unwrap();
    let update = match result {
        StructureBootstrapResult::Frozen { receipt } => RunActivityUpdate {
            work_key: &work_key,
            expected: ActivityState::Running,
            next: ActivityState::Succeeded,
            receipt: Some(&receipt.id),
            failure: None,
        },
        StructureBootstrapResult::Observed { receipt } => RunActivityUpdate {
            work_key: &work_key,
            expected: ActivityState::Running,
            next: ActivityState::Succeeded,
            receipt: Some(&receipt.id),
            failure: None,
        },
        StructureBootstrapResult::Failed { failure, .. } => RunActivityUpdate {
            work_key: &work_key,
            expected: ActivityState::Pending,
            next: if matches!(failure, TargetFailure::Cancelled { .. }) {
                ActivityState::Cancelled
            } else {
                ActivityState::Failed
            },
            receipt: None,
            failure: Some(failure),
        },
    };
    StructureRunRepo::new(connection)
        .transition_activity_in_transaction(owner, update)
        .unwrap();
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RawManifest<'a> {
    source_path: &'a str,
    source_kind: DataSourceKind,
    logical_size: u64,
    logical_sha256: String,
    chunk_bytes: u32,
    chunk_sha256: Vec<String>,
}

fn metadata_identity(path: &std::path::Path, metadata: &std::fs::Metadata) -> String {
    let mut digest = Sha256::new();
    let path = path.as_os_str().as_encoded_bytes();
    digest.update((path.len() as u64).to_le_bytes());
    digest.update(path);
    digest.update(metadata.len().to_le_bytes());
    hash_time(&mut digest, metadata.modified().unwrap());
    let created = metadata.created().ok();
    digest.update([u8::from(created.is_some())]);
    if let Some(created) = created {
        hash_time(&mut digest, created);
    }
    format!("metadata-v2:{}", hex::encode(digest.finalize()))
}

fn hash_time(digest: &mut Sha256, value: SystemTime) {
    let (before, duration) = match value.duration_since(SystemTime::UNIX_EPOCH) {
        Ok(duration) => (false, duration),
        Err(error) => (true, error.duration()),
    };
    digest.update([u8::from(before)]);
    digest.update(duration.as_secs().to_le_bytes());
    digest.update(duration.subsec_nanos().to_le_bytes());
}

#[test]
fn bootstrap_activity_has_an_explicit_schema_and_an_authorization_subject() {
    let fixture = Fixture::new(1);
    let definition = &fixture.definitions[0];
    let json = serde_json::to_value(definition).unwrap();
    assert_eq!(json["kind"], "source_bootstrap");
    assert_eq!(definition.stage, StructureStage::SourceFreeze);
    let subject = StructureInputRef::Intake {
        intake: definition.bootstrap.input.clone(),
    }
    .identity()
    .unwrap();
    assert_eq!(definition.input_subject_id, subject);
    assert_eq!(
        definition.work.input_capability_versions,
        BTreeSet::from([subject])
    );
    for field in [
        "target",
        "view",
        "sourceRevision",
        "sourcePath",
        "generation",
        "receipt",
    ] {
        assert!(json.get(field).is_none(), "{field}");
        assert!(json["bootstrap"].get(field).is_none(), "{field}");
    }
    assert_eq!(
        serde_json::from_value::<BootstrapActivityDefinition>(json).unwrap(),
        *definition
    );
    assert_eq!(definition.key().unwrap(), definition.work.key().unwrap());
    assert_eq!(
        definition.definition_digest().unwrap(),
        canonical_identity_digest("structure-activity-definition-v1", definition,).unwrap()
    );
}

#[test]
fn bootstrap_activity_rejects_other_schema_paths_subjects_and_stages() {
    let fixture = Fixture::new(1);
    let original = serde_json::to_value(&fixture.definitions[0]).unwrap();
    for (field, value) in [
        ("kind", serde_json::json!("read_verification")),
        ("schemaVersion", serde_json::json!(2)),
        ("stage", serde_json::json!("read_verification")),
        ("inputSubjectId", serde_json::json!("unrelated-input")),
        ("sourcePath", serde_json::json!("C:/evidence/input.raw")),
    ] {
        let mut changed = original.clone();
        changed[field] = value;
        assert!(serde_json::from_value::<BootstrapActivityDefinition>(changed).is_err());
    }
    let mut changed = original;
    changed["bootstrap"]["input"]["revision"] = serde_json::json!(0);
    assert!(serde_json::from_value::<BootstrapActivityDefinition>(changed).is_err());
}

#[test]
fn bootstrap_work_key_changes_with_request_ticket_and_adapter_versions() {
    let fixture = Fixture::new(1);
    let original = &fixture.definitions[0];
    let mut altered = original.bootstrap.clone();
    altered.input.ticket_id = uuid::Uuid::new_v4().to_string();
    let ticket =
        BootstrapActivityDefinition::new(altered, "1", "bootstrap-policy-v1", BTreeSet::new())
            .unwrap();
    let adapter = BootstrapActivityDefinition::new(
        original.bootstrap.clone(),
        "2",
        "bootstrap-policy-v1",
        BTreeSet::new(),
    )
    .unwrap();
    let mut altered = original.bootstrap.clone();
    altered.request_sha256 =
        canonical_identity_digest("a-different-request", &"authorized input").unwrap();
    let request =
        BootstrapActivityDefinition::new(altered, "1", "bootstrap-policy-v1", BTreeSet::new())
            .unwrap();
    for definition in [ticket, adapter, request] {
        assert_ne!(definition.key().unwrap(), original.key().unwrap());
        assert_ne!(
            definition.definition_digest().unwrap(),
            original.definition_digest().unwrap()
        );
    }
    let mut self_dependent = original.clone();
    self_dependent.dependencies.insert(original.key().unwrap());
    assert!(self_dependent.validate().is_err());
}

#[test]
fn actual_raw_capture_is_saved_with_common_activity_event_and_full_receipt() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    fixture.record(0, &result);
    let definition = &fixture.definitions[0];
    let saved = StructureRunInputRepo::new(&fixture.connection)
        .find(&fixture.owner, &definition.bootstrap.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.definition, *definition);
    assert_eq!(saved.result, result);
    assert_eq!(saved.intake_owner_id, fixture.owner.owner_id);
    let events = StructureRunRepo::new(&fixture.connection)
        .list_events(&fixture.owner.key, RunPageRequest::default())
        .unwrap();
    let event = events
        .entries
        .iter()
        .find(|event| event.sequence == saved.activity_event_sequence)
        .unwrap();
    assert!(matches!(&event.event, RunEvent::ActivityStateChanged {
        work_key, state: ActivityState::Succeeded, ..
    } if work_key == &definition.key().unwrap()));
}

#[test]
fn identical_result_is_idempotent_and_changed_receipt_conflicts() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    fixture.record(0, &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        let repo = StructureRunInputRepo::new(tx);
        assert!(!repo
            .insert_in_transaction(
                &fixture.owner,
                &fixture.definitions[0],
                &result,
                original_receipt.as_ref()
            )
            .unwrap());
        let mut changed = result.clone();
        if let StructureBootstrapResult::Frozen { receipt } = &mut changed {
            receipt.physical.content_manifest_sha256 =
                canonical_identity_digest("different-body", &"changed").unwrap();
            receipt.id = receipt.canonical_id().unwrap();
        }
        assert!(matches!(
            repo.insert_in_transaction(
                &fixture.owner,
                &fixture.definitions[0],
                &changed,
                original_receipt.as_ref(),
            ),
            Err(StructureRunInputError::Conflict)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn write_requires_an_existing_write_transaction() {
    let mut fixture = Fixture::new(1);
    let result = fixture.fail(0, TargetFailure::IoUnavailable);
    let repo = StructureRunInputRepo::new(&fixture.connection);
    assert!(matches!(
        repo.insert_in_transaction(&fixture.owner, &fixture.definitions[0], &result, None,),
        Err(StructureRunInputError::WriteTransactionRequired)
    ));
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_deferred_tx(|tx| -> DbResult<()> {
        receipt_fixtures::read_registered_run_count(tx).unwrap();
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                &fixture.definitions[0],
                &result,
                original_receipt.as_ref(),
            ),
            Err(StructureRunInputError::WriteTransactionRequired)
        ));
        Err(DbError::System("deliberate deferred-read rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate deferred-read rollback")
    );
}

#[test]
fn result_cannot_be_saved_before_the_common_activity_terminal_event() {
    let mut fixture = Fixture::new(1);
    let result = fixture.fail(0, TargetFailure::IoUnavailable);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                &fixture.definitions[0],
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::ActivityOutcome)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn rollback_removes_input_common_activity_completion_and_event_together() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    let definition = &fixture.definitions[0];
    ready_for_terminal(&fixture.connection, &fixture.owner, definition, &result);
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&fixture.owner.key)
        .unwrap()
        .unwrap()
        .event_sequence;
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        complete_activity(tx, &fixture.owner, definition, &result);
        assert!(StructureRunInputRepo::new(tx)
            .insert_in_transaction(
                &fixture.owner,
                definition,
                &result,
                original_receipt.as_ref()
            )
            .unwrap());
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
    assert!(StructureRunInputRepo::new(&fixture.connection)
        .find(&fixture.owner, &definition.bootstrap.input.ticket_id)
        .unwrap()
        .is_none());
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&fixture.owner.key)
            .unwrap()
            .unwrap()
            .event_sequence,
        before
    );
    assert_eq!(
        StructureActivityRepo::new(&fixture.connection)
            .get(
                &fixture.owner.key.case_id,
                &fixture.owner.activity_run_id().unwrap(),
                &definition.key().unwrap(),
            )
            .unwrap()
            .unwrap()
            .state,
        ActivityState::Running
    );
}

#[test]
fn missing_input_and_cancellation_keep_exact_failures_and_no_receipt() {
    let mut fixture = Fixture::new(2);
    let missing = fixture.fail(0, TargetFailure::IoUnavailable);
    let cancelled = fixture.fail(
        1,
        TargetFailure::Cancelled {
            scope: CancellationScope::Source,
        },
    );
    for (index, result) in [missing, cancelled].iter().enumerate() {
        fixture.record(index, result);
        let record = StructureRunInputRepo::new(&fixture.connection)
            .find_by_work(&fixture.owner, &fixture.definitions[index].key().unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(&record.result, result);
        assert!(serde_json::to_value(&record.result)
            .unwrap()
            .get("receipt")
            .is_none());
    }
}

#[test]
fn current_attempt_statistics_distinguish_frozen_failed_cancelled_and_unrecorded() {
    let mut fixture = Fixture::new(4);
    fixture.record(0, &fixture.freeze(0));
    fixture.record(1, &fixture.fail(1, TargetFailure::IoUnavailable));
    fixture.record(
        2,
        &fixture.fail(
            2,
            TargetFailure::Cancelled {
                scope: CancellationScope::Run,
            },
        ),
    );
    let stats = StructureRunInputRepo::new(&fixture.connection)
        .current_attempt_statistics(&fixture.owner)
        .unwrap();
    assert_eq!(
        (
            stats.registered,
            stats.frozen,
            stats.failed,
            stats.cancelled,
            stats.unrecorded
        ),
        (4, 1, 2, 1, 1)
    );
}

#[test]
fn historical_body_survives_source_revision_ticket_and_source_database_removal() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    fixture.record(0, &result);
    let input = &fixture.definitions[0].bootstrap.input;
    DataSourceRepo::new(&fixture.connection)
        .delete_cascade_with_audit(
            &DataSourceId(input.source_id.clone()),
            "Delete registered test source",
        )
        .unwrap();
    receipt_fixtures::delete_intake_after_recording(&fixture.connection, input).unwrap();
    let database = fixture
        .root
        .path()
        .join("sources")
        .join(&input.source_id)
        .join("source.db");
    std::fs::remove_file(database).unwrap();
    let reopened = CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let saved = StructureRunInputRepo::new(&reopened)
        .find(&fixture.owner, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.result, result);
    assert_eq!(
        StructureRunInputRepo::new(&reopened)
            .list(&fixture.owner, RunInputPageRequest::default())
            .unwrap()
            .entries
            .len(),
        1
    );
}

#[test]
fn replaced_current_revision_preserves_the_exact_frozen_history() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    let definition = &fixture.definitions[0];
    let input = &definition.bootstrap.input;
    let (_, content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    let mut changed = content;
    changed.metadata_identity = Some(format!(
        "metadata-v2:{}",
        canonical_identity_digest("changed", &"revision").unwrap()
    ));
    SourceRevisionRepo::new(&fixture.connection)
        .bind(&input.case_id, &input.source_id, &changed, true)
        .unwrap();
    ready_for_terminal(&fixture.connection, &fixture.owner, definition, &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    fixture
        .connection
        .with_immediate_tx(|tx| -> DbResult<()> {
            complete_activity(tx, &fixture.owner, definition, &result);
            assert!(StructureRunInputRepo::new(tx)
                .insert_in_transaction(
                    &fixture.owner,
                    definition,
                    &result,
                    original_receipt.as_ref(),
                )
                .unwrap());
            Ok(())
        })
        .unwrap();
    let saved = StructureRunInputRepo::new(&fixture.connection)
        .find(&fixture.owner, &input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.result, result);
    let StructureBootstrapResult::Frozen { receipt } = saved.result else {
        unreachable!()
    };
    assert_eq!(receipt.capture.source.revision, 1);
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&input.case_id, &input.source_id)
            .unwrap()
            .0
            .revision,
        2
    );
}

#[test]
fn a_changed_receipt_cannot_substitute_for_the_exact_historical_metadata() {
    let mut fixture = Fixture::new(1);
    let mut result = fixture.freeze(0);
    let definition = &fixture.definitions[0];
    let input = &definition.bootstrap.input;
    let (_, mut replacement) = SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .unwrap();
    replacement.metadata_identity = Some(format!(
        "metadata-v2:{}",
        canonical_identity_digest("replacement", &"different-source-metadata").unwrap()
    ));
    SourceRevisionRepo::new(&fixture.connection)
        .bind(&input.case_id, &input.source_id, &replacement, true)
        .unwrap();
    if let StructureBootstrapResult::Frozen { receipt } = &mut result {
        receipt.physical.metadata_identity = replacement.metadata_identity.unwrap();
        receipt.id = receipt.canonical_id().unwrap();
    }
    ready_for_terminal(&fixture.connection, &fixture.owner, definition, &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        complete_activity(tx, &fixture.owner, definition, &result);
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                definition,
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::StaleCapture)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn a_recomputed_receipt_must_match_the_actual_persisted_bootstrap_body() {
    let mut fixture = Fixture::new(1);
    let mut result = fixture.freeze(0);
    if let StructureBootstrapResult::Frozen { receipt } = &mut result {
        receipt.physical.content_manifest_sha256 =
            canonical_identity_digest("different-manifest", &"changed").unwrap();
        receipt.id = receipt.canonical_id().unwrap();
    }
    let definition = &fixture.definitions[0];
    ready_for_terminal(&fixture.connection, &fixture.owner, definition, &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        complete_activity(tx, &fixture.owner, definition, &result);
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                definition,
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::StaleCapture)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn frozen_input_with_an_unavailable_physical_file_records_only_historical_freeze() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    let input = fixture.definitions[0].bootstrap.input.clone();
    let path = fixture.root.path().join(format!("{}.raw", input.source_id));
    std::fs::remove_file(path).unwrap();
    fixture.record(0, &result);
    assert_eq!(
        StructureRunInputRepo::new(&fixture.connection)
            .find(&fixture.owner, &input.ticket_id)
            .unwrap()
            .unwrap()
            .result,
        result
    );
}

#[test]
fn current_run_owner_and_authorized_ticket_are_required_for_new_records() {
    let mut fixture = Fixture::new(1);
    let result = fixture.fail(0, TargetFailure::IoUnavailable);
    let mut wrong = fixture.owner.clone();
    wrong.owner_id = "different-owner".into();
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &wrong,
                &fixture.definitions[0],
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::LostOwner)
        ));
        let mut changed = fixture.definitions[0].bootstrap.clone();
        changed.input.ticket_id = uuid::Uuid::new_v4().to_string();
        let changed =
            BootstrapActivityDefinition::new(changed, "1", "bootstrap-policy-v1", BTreeSet::new())
                .unwrap();
        let other_result = StructureBootstrapResult::Failed {
            definition: changed.bootstrap.clone(),
            failure: TargetFailure::IoUnavailable,
        };
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                &changed,
                &other_result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::Authorization)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn failed_result_must_match_the_actual_intake_failure() {
    let mut fixture = Fixture::new(1);
    let actual = fixture.fail(0, TargetFailure::IoUnavailable);
    let changed = StructureBootstrapResult::Failed {
        definition: actual.definition().clone(),
        failure: TargetFailure::Cancelled {
            scope: CancellationScope::Run,
        },
    };
    let original_receipt = original_source_receipt(fixture.root.path(), &changed);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        complete_activity(tx, &fixture.owner, &fixture.definitions[0], &changed);
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                &fixture.definitions[0],
                &changed,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::IntakeOutcome)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn row_and_byte_budgets_preserve_a_fixed_input_page() {
    let mut fixture = Fixture::new(3);
    fixture.record(0, &fixture.fail(0, TargetFailure::IoUnavailable));
    fixture.record(1, &fixture.fail(1, TargetFailure::IoUnavailable));
    let repo = StructureRunInputRepo::new(&fixture.connection);
    let first = repo
        .list(
            &fixture.owner,
            RunInputPageRequest {
                limit: 1,
                ..Default::default()
            },
        )
        .unwrap();
    let cursor = first.next_cursor.unwrap();
    fixture.record(2, &fixture.fail(2, TargetFailure::IoUnavailable));
    let repo = StructureRunInputRepo::new(&fixture.connection);
    let second = repo
        .list(
            &fixture.owner,
            RunInputPageRequest {
                limit: 1,
                cursor: Some(cursor.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(second.entries.len(), 1);
    assert_eq!(second.high_water, first.high_water);
    assert!(second.next_cursor.is_none());
    let all = repo
        .list(&fixture.owner, RunInputPageRequest::default())
        .unwrap();
    assert_eq!(all.entries.len(), 3);
    assert!(all.high_water > first.high_water);
    assert!(matches!(
        repo.list(
            &fixture.owner,
            RunInputPageRequest {
                max_bytes: 1,
                ..Default::default()
            }
        ),
        Err(StructureRunInputError::Limit)
    ));
    let mut wrong = fixture.owner.clone();
    wrong.attempt_id = "different-attempt".into();
    assert!(matches!(
        repo.list(
            &wrong,
            RunInputPageRequest {
                cursor: Some(cursor),
                ..Default::default()
            }
        ),
        Err(StructureRunInputError::InvalidCursor)
    ));
}

#[test]
fn migration_prevents_update_delete_and_replace_of_stored_inputs() {
    let mut fixture = Fixture::new(1);
    fixture.record(0, &fixture.fail(0, TargetFailure::IoUnavailable));
    receipt_fixtures::assert_stored_run_input_mutations_rejected(&fixture.connection).unwrap();
    assert_eq!(
        StructureRunInputRepo::new(&fixture.connection)
            .list(&fixture.owner, RunInputPageRequest::default())
            .unwrap()
            .entries
            .len(),
        1
    );
}

#[test]
fn an_intake_pending_state_cannot_claim_a_completed_failure() {
    let mut fixture = Fixture::new(1);
    let definition = &fixture.definitions[0];
    let result = StructureBootstrapResult::Failed {
        definition: definition.bootstrap.clone(),
        failure: TargetFailure::IoUnavailable,
    };
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        complete_activity(tx, &fixture.owner, definition, &result);
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                definition,
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::IntakeOutcome)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn a_later_attempt_records_the_original_freeze_owner_without_rewriting_the_receipt() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    fixture.record(0, &result);
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&fixture.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: fixture.owner.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    runs.retry(&fixture.owner, RunState::Interrupted, &next)
        .unwrap();
    runs.transition(&next, RunState::Queued, RunState::Running)
        .unwrap();
    runs.register_bootstrap_activities(&next, std::slice::from_ref(&fixture.definitions[0]))
        .unwrap();
    ready_for_terminal(&fixture.connection, &next, &fixture.definitions[0], &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    fixture
        .connection
        .with_immediate_tx(|tx| -> DbResult<()> {
            complete_activity(tx, &next, &fixture.definitions[0], &result);
            assert!(StructureRunInputRepo::new(tx)
                .insert_in_transaction(
                    &next,
                    &fixture.definitions[0],
                    &result,
                    original_receipt.as_ref()
                )
                .unwrap());
            Ok(())
        })
        .unwrap();
    let repo = StructureRunInputRepo::new(&fixture.connection);
    let saved = repo
        .find(&next, &fixture.definitions[0].bootstrap.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(saved.owner, next);
    assert_eq!(saved.intake_owner_id, fixture.owner.owner_id);
    assert_eq!(saved.result, result);
    assert_eq!(
        repo.find(
            &fixture.owner,
            &fixture.definitions[0].bootstrap.input.ticket_id
        )
        .unwrap()
        .unwrap()
        .result,
        result
    );
    assert!(matches!(
        repo.current_attempt_statistics(&fixture.owner),
        Err(StructureRunInputError::LostOwner)
    ));
    let stats = repo.current_attempt_statistics(&next).unwrap();
    assert_eq!((stats.registered, stats.frozen, stats.failed), (1, 1, 0));
}

#[test]
fn deleting_a_case_cascades_its_actual_bootstrap_input_history() {
    use persistence_sqlite::repositories::case_repo::CaseRepo;
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    fixture.record(0, &result);
    assert!(receipt_fixtures::delete_run_inputs_without_case_deletion(
        &fixture.connection,
        &fixture.owner.key.case_id,
    )
    .is_err());
    test_fixtures::insert_case(&fixture.connection, "unrelated-input-case", "Other case").unwrap();
    CaseRepo::new(&fixture.connection)
        .delete(&CaseId(fixture.owner.key.case_id.clone()))
        .unwrap();
    receipt_fixtures::assert_bootstrap_history_empty_and_consistent(&fixture.connection).unwrap();
    assert!(CaseRepo::new(&fixture.connection)
        .find_by_id(&CaseId("unrelated-input-case".into()))
        .unwrap()
        .is_some());
}

#[test]
fn attempt_input_statistics_count_only_the_actual_selected_input_members() {
    use persistence_sqlite::repositories::structure_run_control_repo::{
        RunAttemptSelection, StructureRunControlRepo,
    };
    let mut fixture = Fixture::new(2);
    fixture.record(0, &fixture.freeze(0));
    fixture.record(1, &fixture.fail(1, TargetFailure::IoUnavailable));
    let selection = RunAttemptSelection {
        target_ids: BTreeSet::from([fixture.definitions[0].input_subject_id.clone()]),
        work_keys: BTreeSet::from([fixture.definitions[0].key().unwrap()]),
        input_source_ids: BTreeSet::from([fixture.definitions[0]
            .bootstrap
            .input
            .source_id
            .clone()]),
    };
    StructureRunControlRepo::new(&fixture.connection)
        .record_attempt_selection(&fixture.owner, &selection)
        .unwrap();
    let stats = StructureRunInputRepo::new(&fixture.connection)
        .current_attempt_statistics(&fixture.owner)
        .unwrap();
    assert_eq!(
        (
            stats.registered,
            stats.frozen,
            stats.failed,
            stats.unrecorded
        ),
        (1, 1, 0, 0)
    );
    assert!(matches!(
        StructureRunInputRepo::new(&fixture.connection)
            .find(
                &fixture.owner,
                &fixture.definitions[1].bootstrap.input.ticket_id
            )
            .unwrap()
            .unwrap()
            .result,
        StructureBootstrapResult::Failed { .. }
    ));
}

#[test]
fn common_state_without_a_matching_common_event_cannot_record_input_success() {
    let mut fixture = Fixture::new(1);
    let result = fixture.freeze(0);
    let definition = &fixture.definitions[0];
    ready_for_terminal(&fixture.connection, &fixture.owner, definition, &result);
    let receipt_id = match &result {
        StructureBootstrapResult::Frozen { receipt } => receipt.id.as_str(),
        StructureBootstrapResult::Observed { receipt } => receipt.id.as_str(),
        _ => unreachable!(),
    };
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        assert!(StructureActivityRepo::new(tx)
            .transition(
                &fixture.owner.key.case_id,
                &fixture.owner.activity_run_id().unwrap(),
                &definition.key().unwrap(),
                &fixture.owner.attempt_id,
                &fixture.owner.owner_id,
                ActivityState::Running,
                ActivityState::Succeeded,
                Some(receipt_id),
                None,
            )
            .unwrap());
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                definition,
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::ActivityOutcome)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn frozen_capture_with_an_unregistered_revision_cannot_be_recorded() {
    let mut fixture = Fixture::new(1);
    let mut result = fixture.freeze(0);
    if let StructureBootstrapResult::Frozen { receipt } = &mut result {
        receipt.capture.source.revision += 1;
        receipt.id = receipt.canonical_id().unwrap();
    }
    let definition = &fixture.definitions[0];
    ready_for_terminal(&fixture.connection, &fixture.owner, definition, &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    let rolled_back = fixture.connection.with_immediate_tx(|tx| -> DbResult<()> {
        complete_activity(tx, &fixture.owner, definition, &result);
        assert!(matches!(
            StructureRunInputRepo::new(tx).insert_in_transaction(
                &fixture.owner,
                definition,
                &result,
                original_receipt.as_ref()
            ),
            Err(StructureRunInputError::IntakeOutcome)
        ));
        Err(DbError::System("deliberate run-input rollback".into()))
    });
    assert!(
        matches!(rolled_back, Err(DbError::System(message)) if message == "deliberate run-input rollback")
    );
}

#[test]
fn result_page_rejects_all_cross_scope_cursor_substitutions() {
    let mut fixture = Fixture::new(2);
    fixture.record(0, &fixture.fail(0, TargetFailure::IoUnavailable));
    fixture.record(1, &fixture.fail(1, TargetFailure::IoUnavailable));
    let repo = StructureRunInputRepo::new(&fixture.connection);
    let first = repo
        .list(
            &fixture.owner,
            RunInputPageRequest {
                limit: 1,
                ..Default::default()
            },
        )
        .unwrap();
    let cursor = first.next_cursor.unwrap();
    let mut changed = vec![fixture.owner.clone(); 4];
    changed[0].key.case_id = uuid::Uuid::new_v4().to_string();
    changed[1].key.run_id = uuid::Uuid::new_v4().to_string();
    changed[2].attempt_id = uuid::Uuid::new_v4().to_string();
    changed[3].owner_id = uuid::Uuid::new_v4().to_string();
    for owner in changed {
        assert!(matches!(
            repo.list(
                &owner,
                RunInputPageRequest {
                    cursor: Some(cursor.clone()),
                    ..Default::default()
                }
            ),
            Err(StructureRunInputError::InvalidCursor)
        ));
        assert!(repo
            .find(&owner, &fixture.definitions[0].bootstrap.input.ticket_id)
            .unwrap()
            .is_none());
    }
}

#[test]
fn equivalent_definition_json_member_order_uses_the_same_typed_identity() {
    let mut fixture = Fixture::new(1);
    let result = fixture.fail(0, TargetFailure::IoUnavailable);
    let json = serde_json::to_value(&fixture.definitions[0]).unwrap();
    let parsed = serde_json::from_value::<BootstrapActivityDefinition>(json).unwrap();
    assert_eq!(
        parsed.definition_digest().unwrap(),
        fixture.definitions[0].definition_digest().unwrap()
    );
    fixture.record(0, &result);
    let original_receipt = original_source_receipt(fixture.root.path(), &result);
    fixture
        .connection
        .with_immediate_tx(|tx| -> DbResult<()> {
            assert!(!StructureRunInputRepo::new(tx)
                .insert_in_transaction(&fixture.owner, &parsed, &result, original_receipt.as_ref())
                .unwrap());
            Ok(())
        })
        .unwrap();
}
