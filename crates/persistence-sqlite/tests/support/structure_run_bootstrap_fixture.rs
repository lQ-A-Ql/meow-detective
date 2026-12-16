use std::{collections::BTreeSet, io::Read, path::PathBuf, time::SystemTime};

use chrono::Utc;
use domain::{
    structure::{
        canonical_identity, canonical_identity_digest, AcquisitionId, ActivityState,
        BootstrapActivityDefinition, BootstrapLogicalIdentity, BootstrapPhysicalIdentity,
        BootstrapPhysicalMember, ByteCoverage, ByteRange, ByteRangeSet, CapabilityIntegrity,
        CapabilityKind, CapabilityRef, DigestVerification, OrderingRequirement, ReadPriority,
        RunKey, RunOwner, RunRequestEnvelope, RunState, SourceCaptureRef, SourceRevisionContent,
        StructureBootstrapDefinition, StructureBootstrapReceipt, StructureBootstrapResult,
        StructureBootstrapSourceKind, StructureGoal, StructureInputRef, StructureIntakeRef,
        StructureResourcePolicy, StructureSubmission, TargetCoverage, TargetFailure, TargetResult,
        TargetSelector, TargetStatus, VersionSelection, WorkIdentity, STRUCTURE_BOOTSTRAP_SCHEMA,
    },
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_source::{
    repositories::source_meta_repo::SourceMetaRepo, SourceReadSession, SourceWriteSession,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    source_revision_repo::SourceRevisionRepo,
    structure_activity_repo::ActivityRecord,
    structure_intake_repo::{StructureIntakeRecord, StructureIntakeRepo},
    structure_run_input_repo::{RunInputSourceReceipt, StructureRunInputRepo},
    structure_run_repo::{
        RunActivityRegistration, RunActivityUpdate, RunRegistration, StructureRunRepo,
    },
};
use persistence_sqlite::{test_fixtures::insert_case, CaseWriteAccess, CaseWriteSession};
use serde::Serialize;
use sha2::{Digest, Sha256};

pub struct Fixture {
    pub connection: CaseWriteSession,
    pub root: tempfile::TempDir,
    pub owner: RunOwner,
    pub definitions: Vec<BootstrapActivityDefinition>,
    pub content_receipt: StructureBootstrapReceipt,
    pub content_path: PathBuf,
    pub content_target: TargetSelector,
}

impl Fixture {
    pub fn new(count: usize, select_content: bool) -> Self {
        let parent = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../target/test-structure-run-bootstrap");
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
        insert_case(
            &connection,
            &owner.key.case_id,
            "Bootstrap registration and aggregation",
        )
        .unwrap();
        let content_input = input(&owner.key.case_id);
        let content_path = raw_path(root.path(), &content_input);
        std::fs::write(
            &content_path,
            b"retained evidence with independently readable content",
        )
        .unwrap();
        let authorization = submission(
            &owner.key.case_id,
            vec![StructureInputRef::Intake {
                intake: content_input.clone(),
            }],
            vec![],
        );
        let content_definition = definition(&content_input, &authorization.fingerprint().unwrap());
        save_ticket(&connection, &content_definition, &content_path);
        let content_receipt = freeze(
            &connection,
            root.path(),
            &content_definition,
            "retained-content-producer",
        );
        let content_target = TargetSelector::Block {
            view_id: canonical_identity("registered-source-view-v1", &content_receipt.capture)
                .unwrap(),
            range: ByteRange::new(0, content_receipt.logical.logical_size).unwrap(),
        };
        let new_inputs = (0..count)
            .map(|_| input(&owner.key.case_id))
            .collect::<Vec<_>>();
        let mut inputs = vec![StructureInputRef::Registered {
            capture: content_receipt.capture.clone(),
        }];
        inputs.extend(
            new_inputs
                .iter()
                .cloned()
                .map(|intake| StructureInputRef::Intake { intake }),
        );
        let request = submission(
            &owner.key.case_id,
            inputs,
            if select_content {
                vec![content_target.clone()]
            } else {
                vec![]
            },
        );
        let request_digest = request.fingerprint().unwrap();
        let definitions = new_inputs
            .iter()
            .map(|input| {
                let bootstrap = definition(input, &request_digest);
                let path = raw_path(root.path(), input);
                std::fs::write(&path, b"newly authorized physical source bytes").unwrap();
                save_ticket(&connection, &bootstrap, &path);
                BootstrapActivityDefinition::new(
                    bootstrap,
                    "1",
                    "bootstrap-policy-v1",
                    BTreeSet::new(),
                )
                .unwrap()
            })
            .collect::<Vec<_>>();
        let runs = StructureRunRepo::new(&connection);
        runs.create(&RunRegistration {
            owner: owner.clone(),
            client_request_key: uuid::Uuid::new_v4().to_string(),
            request: RunRequestEnvelope::from_json(
                "structure-submission-v1",
                request_digest,
                &serde_json::to_string(&request).unwrap(),
            )
            .unwrap(),
            engine_version: "structure-runtime-v1".into(),
            policy_version: "bootstrap-policy-v1".into(),
            job_id: None,
        })
        .unwrap();
        runs.transition(&owner, RunState::Queued, RunState::Running)
            .unwrap();
        Self {
            connection,
            root,
            owner,
            definitions,
            content_receipt,
            content_path,
            content_target,
        }
    }

    pub fn register(&self) -> usize {
        StructureRunRepo::new(&self.connection)
            .register_bootstrap_activities(&self.owner, &self.definitions)
            .unwrap()
    }

    pub fn frozen(&self, index: usize, producer: &str) -> StructureBootstrapResult {
        StructureBootstrapResult::Frozen {
            receipt: Box::new(freeze(
                &self.connection,
                self.root.path(),
                &self.definitions[index].bootstrap,
                producer,
            )),
        }
    }

    pub fn failed(&self, index: usize, failure: TargetFailure) -> StructureBootstrapResult {
        let definition = self.definitions[index].bootstrap.clone();
        let input = &definition.input;
        if failure == TargetFailure::IoUnavailable {
            let path = raw_path(self.root.path(), input);
            std::fs::remove_file(&path).unwrap();
            assert_eq!(
                std::fs::File::open(path).unwrap_err().kind(),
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

    pub fn prepare_input_terminal(&self, index: usize, result: &StructureBootstrapResult) {
        if result.receipt_id().is_some() {
            self.start(&self.definitions[index].key().unwrap());
        }
    }

    pub fn complete_input_state(&self, index: usize, result: &StructureBootstrapResult) {
        let mut connection =
            CaseWriteSession::open_existing(&self.root.path().join("app.db")).unwrap();
        connection
            .with_immediate_tx(|transaction| {
                self.complete_input_state_in_transaction(transaction, index, result);
                Ok::<_, persistence_sqlite::DbError>(())
            })
            .unwrap();
    }

    fn complete_input_state_in_transaction(
        &self,
        connection: &impl CaseWriteAccess,
        index: usize,
        result: &StructureBootstrapResult,
    ) {
        let work_key = self.definitions[index].key().unwrap();
        let update = match result {
            StructureBootstrapResult::Frozen { .. } | StructureBootstrapResult::Observed { .. } => {
                RunActivityUpdate {
                    work_key: &work_key,
                    expected: ActivityState::Running,
                    next: ActivityState::Succeeded,
                    receipt: result.receipt_id(),
                    failure: None,
                }
            }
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
            .transition_activity_in_transaction(&self.owner, update)
            .unwrap();
    }

    pub fn record_input(&self, index: usize, result: &StructureBootstrapResult) {
        self.prepare_input_terminal(index, result);
        let original_receipt = self.source_receipt(result);
        let mut connection =
            CaseWriteSession::open_existing(&self.root.path().join("app.db")).unwrap();
        connection
            .with_immediate_tx(|transaction| {
                self.complete_input_state_in_transaction(transaction, index, result);
                assert!(StructureRunInputRepo::new(transaction)
                    .insert_in_transaction(
                        &self.owner,
                        &self.definitions[index],
                        result,
                        original_receipt.as_ref(),
                    )
                    .unwrap());
                Ok::<_, persistence_sqlite::DbError>(())
            })
            .unwrap();
    }

    fn source_receipt(&self, result: &StructureBootstrapResult) -> Option<RunInputSourceReceipt> {
        let (source, key) = match result {
            StructureBootstrapResult::Frozen { receipt } => {
                (&receipt.capture.source, "structure-bootstrap:receipt:v1")
            }
            StructureBootstrapResult::Observed { receipt } => (
                &receipt.capture.source,
                "structure-bootstrap:observation-receipt:v1",
            ),
            StructureBootstrapResult::Failed { .. } => return None,
        };
        let control = SourceReadSession::open_registered(
            &self.connection,
            self.root.path(),
            &DataSourceId(source.source_id.clone()),
        )
        .unwrap();
        Some(RunInputSourceReceipt {
            source_id: source.source_id.clone(),
            receipt_json: SourceMetaRepo::new(&control).read(key).unwrap().unwrap(),
        })
    }

    pub fn start(&self, work_key: &str) {
        for (expected, next) in [
            (ActivityState::Pending, ActivityState::Ready),
            (ActivityState::Ready, ActivityState::Admitted),
            (ActivityState::Admitted, ActivityState::Running),
        ] {
            StructureRunRepo::new(&self.connection)
                .transition_activity(
                    &self.owner,
                    RunActivityUpdate {
                        work_key,
                        expected,
                        next,
                        receipt: None,
                        failure: None,
                    },
                )
                .unwrap();
        }
    }

    pub fn standard(
        &self,
        dependencies: BTreeSet<String>,
        range: ByteRange,
    ) -> RunActivityRegistration {
        let view_id = match &self.content_target {
            TargetSelector::Block { view_id, .. } => view_id.clone(),
            _ => unreachable!(),
        };
        let target = TargetSelector::Block {
            view_id: view_id.clone(),
            range,
        };
        let capability = CapabilityRef::new(
            self.content_target.identity().unwrap(),
            view_id,
            CapabilityKind::AcquiredBytes,
            self.content_receipt.capture.source.revision,
            CapabilityIntegrity::ContentVerified {
                manifest_sha256: self
                    .content_receipt
                    .physical
                    .content_manifest_sha256
                    .clone(),
                content_sha256: self.content_receipt.logical.logical_sha256.clone(),
            },
            coverage(
                self.content_receipt.logical.logical_size,
                self.full_range(),
                true,
            ),
        )
        .unwrap();
        let work = WorkIdentity {
            operation_id: "registered-range-read".into(),
            adapter_id: "registered-range".into(),
            adapter_version: "1".into(),
            goal_id: "range-read".into(),
            input_capability_versions: BTreeSet::from([capability.id]),
            selector_sha256: canonical_identity_digest("target-selector-v1", &target).unwrap(),
            version_witness_sha256: self.content_receipt.logical.logical_sha256.clone(),
            scope_witness_sha256: canonical_identity_digest(
                "source-capture-v1",
                &self.content_receipt.capture,
            )
            .unwrap(),
            ordering: OrderingRequirement::Unordered,
            policy_version: "registered-range-v1".into(),
        };
        let definition = serde_json::json!({
            "work": work, "stage": "read_verification",
            "subject": {"kind":"target","selector":target},
            "scopeId": canonical_identity("structure-source-scope-v1", &self.content_receipt.capture).unwrap(),
            "requiredCapabilities": ["block_range"],
            "requestedCoverage": coverage(self.content_receipt.logical.logical_size, range, false),
            "dependencies": dependencies, "parameters": {"sourceCapture": self.content_receipt.capture},
        });
        RunActivityRegistration {
            activity: ActivityRecord {
                case_id: self.owner.key.case_id.clone(),
                run_id: self.owner.activity_run_id().unwrap(),
                work_key: work.key().unwrap(),
                attempt_id: self.owner.attempt_id.clone(),
                owner_id: self.owner.owner_id.clone(),
                definition_sha256: canonical_identity_digest(
                    "structure-activity-definition-v1",
                    &definition,
                )
                .unwrap(),
                input_capability_ids: work.input_capability_versions,
                target_id: target.identity().unwrap(),
                state: ActivityState::Pending,
                output_receipt: None,
                failure: None,
            },
            definition,
            dependencies,
        }
    }

    pub fn full_range(&self) -> ByteRange {
        ByteRange::new(0, self.content_receipt.logical.logical_size).unwrap()
    }

    pub fn verified_target(&self, range: ByteRange) -> TargetResult {
        let actual = std::fs::read(&self.content_path).unwrap();
        assert_eq!(
            hex::encode(Sha256::digest(&actual)),
            self.content_receipt.logical.logical_sha256
        );
        let target = match &self.content_target {
            TargetSelector::Block { view_id, .. } => TargetSelector::Block {
                view_id: view_id.clone(),
                range,
            },
            _ => unreachable!(),
        };
        let result = TargetResult {
            target_id: target.identity().unwrap(),
            status: TargetStatus::Verified,
            required_capabilities: BTreeSet::from([CapabilityKind::BlockRange]),
            coverage: coverage(actual.len() as u64, range, true),
            evidence_ids: BTreeSet::from([self.content_receipt.id.clone()]),
            error: None,
        };
        result.validate().unwrap();
        result
    }

    pub fn record_content(&self) {
        let result = self.verified_target(self.full_range());
        StructureRunRepo::new(&self.connection)
            .record_target(&self.owner, &result)
            .unwrap();
    }
}

fn input(case_id: &str) -> StructureIntakeRef {
    StructureIntakeRef {
        case_id: case_id.into(),
        ticket_id: uuid::Uuid::new_v4().to_string(),
        source_id: uuid::Uuid::new_v4().to_string(),
        acquisition_id: AcquisitionId::new(uuid::Uuid::new_v4().to_string()).unwrap(),
    }
}

fn definition(input: &StructureIntakeRef, digest: &str) -> StructureBootstrapDefinition {
    StructureBootstrapDefinition {
        schema_version: STRUCTURE_BOOTSTRAP_SCHEMA,
        input: input.clone(),
        request_sha256: digest.into(),
        source_kind: StructureBootstrapSourceKind::RawFile,
    }
}

fn submission(
    case_id: &str,
    inputs: Vec<StructureInputRef>,
    targets: Vec<TargetSelector>,
) -> StructureSubmission {
    StructureSubmission {
        case_id: case_id.into(),
        inputs,
        targets,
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

fn raw_path(root: &std::path::Path, input: &StructureIntakeRef) -> PathBuf {
    root.join(format!("{}.raw", input.source_id))
}

fn save_ticket(
    connection: &impl CaseWriteAccess,
    definition: &StructureBootstrapDefinition,
    path: &std::path::Path,
) {
    StructureIntakeRepo::new(connection).insert_pending(&StructureIntakeRecord::pending(
        definition.input.clone(), definition.request_sha256.clone(),
        serde_json::json!({"definition": definition, "sourcePath": path.canonicalize().unwrap()}).to_string(),
    ).unwrap()).unwrap();
}

fn coverage(size: u64, range: ByteRange, verified: bool) -> TargetCoverage {
    TargetCoverage::Bytes(ByteCoverage {
        target_size: size,
        requested: vec![range],
        verified: if verified { vec![range] } else { vec![] },
        native_holes: vec![],
        unknown: if verified { vec![] } else { vec![range] },
        unreadable: vec![],
    })
}

fn freeze(
    connection: &impl CaseWriteAccess,
    root: &std::path::Path,
    definition: &StructureBootstrapDefinition,
    producer: &str,
) -> StructureBootstrapReceipt {
    let input = &definition.input;
    let path = raw_path(root, input).canonicalize().unwrap();
    let mut file = std::fs::File::open(&path).unwrap();
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).unwrap();
    let metadata = file.metadata().unwrap();
    let logical_sha256 = hex::encode(Sha256::digest(&bytes));
    let metadata_identity = metadata_identity(&path, &metadata);
    DataSourceRepo::new(connection)
        .insert_with_storage(
            &CaseId(input.case_id.clone()),
            &DataSource {
                id: DataSourceId(input.source_id.clone()),
                name: "Authorized RAW".into(),
                kind: DataSourceKind::Raw,
                source_path: path.clone(),
                imported_at: Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            },
            &persistence_source::control::source_storage(&input.source_id, None, None),
        )
        .unwrap();
    let mut content = SourceRevisionContent::captured(
        input.acquisition_id.clone(),
        bytes.len() as u64,
        Some(metadata_identity.clone()),
        logical_sha256.clone(),
    );
    content.container_sha256 = Some(logical_sha256.clone());
    content.container_sha256_status = DigestVerification::Verified;
    let reference = SourceRevisionRepo::new(connection)
        .bind(&input.case_id, &input.source_id, &content, false)
        .unwrap();
    let capture = SourceCaptureRef::new(reference, input.acquisition_id.clone()).unwrap();
    let manifest = RawManifest {
        source_path: path.to_str().unwrap(),
        source_kind: DataSourceKind::Raw,
        logical_size: bytes.len() as u64,
        logical_sha256: logical_sha256.clone(),
        chunk_bytes: 1024 * 1024,
        chunk_sha256: bytes
            .chunks(1024 * 1024)
            .map(|chunk| hex::encode(Sha256::digest(chunk)))
            .collect(),
    };
    let receipt = StructureBootstrapReceipt::new(
        definition.clone(),
        capture.clone(),
        producer.into(),
        BootstrapLogicalIdentity {
            logical_size: bytes.len() as u64,
            logical_sha256: logical_sha256.clone(),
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
                sha256: logical_sha256,
            }],
        },
    )
    .unwrap();
    let control =
        SourceWriteSession::open_or_create(root, &DataSourceId(input.source_id.clone())).unwrap();
    SourceMetaRepo::new(&control)
        .write(
            "structure-bootstrap:receipt:v1",
            &serde_json::to_string(&receipt).unwrap(),
        )
        .unwrap();
    let intakes = StructureIntakeRepo::new(connection);
    assert!(intakes
        .claim(&input.case_id, &input.ticket_id, producer)
        .unwrap());
    intakes
        .freeze(&input.case_id, &input.ticket_id, producer, &capture)
        .unwrap();
    receipt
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
