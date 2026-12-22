use std::{collections::BTreeSet, path::PathBuf};

use domain::evidence_lineage::{
    AssertionDefinition, AssertionSemanticVersion, Confidence, EvidenceRef, EvidenceScope,
    ExecutionEvidenceLink, GenerationRef, LineageDirection, LineageRelationKind, ReceiptKind,
    ReceiptRef, SupportGroup, SupportMember, SupportSemantics, UnavailableReason,
    VerificationClaim, VerificationKind,
};
use domain::structure::{
    canonical_identity_digest, AcquisitionId, ActivityState, ActivitySubject, ByteRange,
    ByteRangeSet, NativeObjectId, NativeVersion, OrderingRequirement, RevisionConsistency, RunKey,
    RunOwner, RunRequestEnvelope, RunState, SnapshotAnalysisReceipt, SourceCaptureRef,
    SourceRevisionContent, SourceRevisionRef, StorageObjectVersion, StorageObjectVersionKind,
    StructureAttemptRef, TargetSelector, WorkIdentity,
};
use domain::{CaseId, DataSourceId};
use lineage_fixtures::LineageRows;
use persistence_sqlite::{
    repositories::{
        ActivityRecord, AdjacencyQuery, AssertionPublication, CaseRepo, DataSourceRepo,
        EvidenceLineageRepo, HeadExpectation, LedgerRepo, LineagePageRequest, LineageRepoError,
        ProjectionProgress, ProjectionRequest, ProjectionState, RunActivityRegistration,
        RunActivityUpdate, RunRegistration, SourceRevisionRepo, StorageObjectRecord,
        StorageObjectRepo, StoredStructureReceipt, StructureReceiptRepo, StructureReceiptScope,
        StructureRunRepo,
    },
    test_fixtures::{self as lineage_fixtures, insert_case, insert_source},
    CaseReadAccess, CaseReadSession, CaseWriteAccess, CaseWriteSession, CaseWriteTx, DbError,
};
use serde_json::json;
#[path = "support/lineage_availability.rs"]
mod availability_acceptance;
#[path = "support/lineage_projection_validation.rs"]
mod projection_validation;
#[path = "support/lineage_publication_inputs.rs"]
mod publication_inputs;
#[path = "support/lineage_query_efficiency.rs"]
mod query_efficiency;
#[path = "support/lineage_sealed_pages.rs"]
mod sealed_pages;
#[path = "support/lineage_version_replay.rs"]
mod version_replay;
use sha2::{Digest, Sha256};

struct Fixture {
    directory: tempfile::TempDir,
    connection: CaseWriteSession,
    facts: LineageFacts,
}

impl Fixture {
    fn new() -> Self {
        let root =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-evidence-lineage");
        std::fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let connection =
            CaseWriteSession::open_or_create(&directory.path().join("app.db")).unwrap();
        connection.run_migrations().unwrap();
        insert_case(&connection, "case-a", "A").unwrap();
        insert_case(&connection, "case-b", "B").unwrap();
        for (source_id, case_id) in [
            ("source-a", "case-a"),
            ("parent-a", "case-a"),
            ("alternate-a", "case-a"),
            ("source-b", "case-b"),
        ] {
            let path = directory.path().join(format!("{source_id}.raw"));
            std::fs::write(&path, format!("native readable bytes for {source_id}")).unwrap();
            insert_source(
                &connection,
                case_id,
                source_id,
                source_id,
                "raw",
                path.to_str().unwrap(),
            )
            .unwrap();
            let bytes = std::fs::read(&path).unwrap();
            SourceRevisionRepo::new(&connection)
                .bind(case_id, source_id, &content(&bytes), false)
                .unwrap();
        }
        let revisions = SourceRevisionRepo::new(&connection);
        let source = revisions.current("case-a", "source-a").unwrap().0;
        let parent = revisions.current("case-a", "parent-a").unwrap().0;
        revisions
            .bind_inputs("case-a", "source-a", std::slice::from_ref(&parent))
            .unwrap();
        Self {
            directory,
            connection,
            facts: LineageFacts { source, parent },
        }
    }

    fn repo(&self) -> EvidenceLineageRepo<'_, persistence_sqlite::ReadWrite> {
        EvidenceLineageRepo::new(&self.connection)
    }

    fn publish(
        &self,
        version: &AssertionSemanticVersion,
    ) -> persistence_sqlite::repositories::AssertionPublicationResult {
        self.repo()
            .publish(&publication(
                version,
                LineageRelationKind::ContentDependency,
                HeadExpectation::Absent,
            ))
            .unwrap()
    }
}

#[derive(Clone)]
struct LineageFacts {
    source: SourceRevisionRef,
    parent: SourceRevisionRef,
}

impl LineageFacts {
    fn fact(&self, key: &str, confidence: Confidence) -> AssertionSemanticVersion {
        fact(
            key,
            EvidenceRef::source_revision(self.source.clone()).unwrap(),
            vec![EvidenceRef::source_revision(self.parent.clone()).unwrap()],
            confidence,
        )
    }
}

fn content(bytes: &[u8]) -> SourceRevisionContent {
    SourceRevisionContent::captured(
        AcquisitionId("capture-lineage".into()),
        bytes.len() as u64,
        None,
        hex::encode(Sha256::digest(bytes)),
    )
}

fn fact(
    key: &str,
    subject: EvidenceRef,
    inputs: Vec<EvidenceRef>,
    confidence: Confidence,
) -> AssertionSemanticVersion {
    let support = SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::AllRequired,
        inputs
            .iter()
            .map(|input| {
                SupportMember::new(
                    input.clone(),
                    "metadata-input",
                    EvidenceScope::subject(),
                    None,
                )
                .unwrap()
            })
            .collect(),
    )
    .unwrap();
    AssertionSemanticVersion::new(AssertionDefinition {
        case_id: subject.case_id().into(),
        logical_key: key.into(),
        subject,
        predicate: "contains".into(),
        scope: EvidenceScope::subject(),
        native_versions: vec![],
        fixed_inputs: inputs,
        support_groups: vec![support],
        confidence,
        assessment_rule: "registered-metadata-v1".into(),
        parser_id: "source-revision-metadata".into(),
        parser_version: "1".into(),
        policy_version: "metadata-analysis/1".into(),
        payload: json!({"observation":"registered-source-metadata"}),
    })
    .unwrap()
}

fn publication<'a>(
    version: &'a AssertionSemanticVersion,
    relation: LineageRelationKind,
    head: HeadExpectation<'a>,
) -> AssertionPublication<'a> {
    AssertionPublication {
        version,
        relation,
        head,
        actor_id: "system",
        projections: &[],
    }
}

fn count(session: &(impl CaseReadAccess + ?Sized), rows: LineageRows) -> u64 {
    lineage_fixtures::count(session, rows).unwrap()
}

enum RolledBack<T> {
    Completed(T),
    Failed(LineageRepoError),
}

impl<T> From<DbError> for RolledBack<T> {
    fn from(error: DbError) -> Self {
        Self::Failed(error.into())
    }
}

fn with_rollback<T>(
    session: &mut CaseWriteSession,
    operation: impl FnOnce(&mut CaseWriteTx<'_>) -> Result<T, LineageRepoError>,
) -> T {
    let result: Result<(), RolledBack<T>> = session.with_immediate_tx(|tx| {
        Err(match operation(tx) {
            Ok(value) => RolledBack::Completed(value),
            Err(error) => RolledBack::Failed(error),
        })
    });
    match result {
        Err(RolledBack::Completed(value)) => value,
        Err(RolledBack::Failed(error)) => panic!("rollback fixture failed: {error}"),
        Ok(()) => unreachable!("rollback fixture must not commit"),
    }
}

fn running(conn: &(impl CaseWriteAccess + ?Sized), run_id: &str) -> RunOwner {
    use domain::structure::{
        ReadPriority, StructureGoal, StructureInputRef, StructureResourcePolicy,
        StructureSubmission, VersionSelection,
    };
    let (source, content) = SourceRevisionRepo::new(conn)
        .current("case-a", "source-a")
        .unwrap();
    let submission = StructureSubmission {
        case_id: "case-a".into(),
        inputs: vec![StructureInputRef::Registered {
            capture: SourceCaptureRef::new(source, content.acquisition_id).unwrap(),
        }],
        targets: vec![],
        version_selection: VersionSelection::Current,
        goals: BTreeSet::from([StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        adapter_hints: BTreeSet::new(),
        import_options: None,
        resource_policy: StructureResourcePolicy {
            bytes: 1024 * 1024,
            readers: 1,
            handles: 2,
            cpu: 1,
            io_domains: 1,
            priority: ReadPriority::Normal,
            deadline_unix_ms: None,
            active_work_items: 16,
            page_rows: 16,
            page_bytes: 4096,
        },
    };
    let owner = RunOwner {
        key: RunKey {
            case_id: "case-a".into(),
            run_id: run_id.into(),
        },
        attempt_id: format!("{run_id}-attempt"),
        owner_id: format!("{run_id}-owner"),
    };
    let registration = RunRegistration {
        owner: owner.clone(),
        client_request_key: format!("{run_id}-submission"),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            submission.fingerprint().unwrap(),
            &serde_json::to_string(&submission).unwrap(),
        )
        .unwrap(),
        engine_version: "structure-runtime-v1".into(),
        policy_version: "metadata-analysis/1".into(),
        job_id: None,
    };
    let repo = StructureRunRepo::new(conn);
    repo.create(&registration).unwrap();
    repo.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    owner
}

fn metadata_receipt(
    fixture: &mut Fixture,
    owner: &RunOwner,
    subject: ActivitySubject,
) -> (SnapshotAnalysisReceipt, String) {
    metadata_receipt_with_checkpoint(fixture, owner, subject, None)
}

fn metadata_receipt_with_checkpoint(
    fixture: &mut Fixture,
    owner: &RunOwner,
    subject: ActivitySubject,
    native_kind: Option<&str>,
) -> (SnapshotAnalysisReceipt, String) {
    let metadata =
        lineage_fixtures::source_revision_json(&fixture.connection, &fixture.facts.source).unwrap();
    let work = WorkIdentity {
        operation_id: "inspect-registered-metadata".into(),
        adapter_id: "source-revision-metadata".into(),
        adapter_version: "1".into(),
        goal_id: "metadata-analysis".into(),
        input_capability_versions: BTreeSet::from(["source-a-metadata@1".into()]),
        selector_sha256: subject.selector_digest().unwrap(),
        version_witness_sha256: canonical_identity_digest(
            "metadata-version",
            &fixture.facts.source,
        )
        .unwrap(),
        scope_witness_sha256: canonical_identity_digest("metadata-scope", &fixture.facts.parent)
            .unwrap(),
        ordering: OrderingRequirement::Unordered,
        policy_version: "metadata-analysis/1".into(),
    };
    let work_key = work.key().unwrap();
    let requested = subject.target().map(|target| {
        let TargetSelector::Block { range, .. } = target else {
            panic!("metadata target fixture requires a block selector")
        };
        domain::structure::TargetCoverage::Bytes(domain::structure::ByteCoverage {
            target_size: metadata.len() as u64,
            requested: vec![*range],
            verified: vec![],
            native_holes: vec![],
            unknown: vec![*range],
            unreadable: vec![],
        })
    });
    let definition = json!({
        "work":work,"subject":subject,"dependencies":[],
        "requestedCoverage":requested,"parameters":null,
    });
    let activity = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: "case-a".into(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work_key.clone(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_sha256: canonical_identity_digest(
                "structure-activity-definition-v1",
                &definition,
            )
            .unwrap(),
            input_capability_ids: work.input_capability_versions.clone(),
            target_id: subject.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies: BTreeSet::new(),
    };
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.register_activities(owner, std::slice::from_ref(&activity))
        .unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        runs.transition_activity(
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
    let dependencies = SourceRevisionRepo::new(&fixture.connection)
        .dependency_revisions(&fixture.facts.source)
        .unwrap();
    let receipt = SnapshotAnalysisReceipt::new(
        fixture.facts.source.clone(),
        dependencies.clone(),
        subject.identity().unwrap(),
        work.input_capability_versions,
        format!("source-metadata-generation-{}", owner.attempt_id),
        canonical_identity_digest("source-read-scope-v1", &dependencies).unwrap(),
        hex::encode(Sha256::digest(metadata.as_bytes())),
        StructureAttemptRef {
            attempt_id: owner.attempt_id.clone(),
            owner: owner.owner_id.clone(),
        },
        "source-revision-metadata".into(),
        "metadata-analysis/1".into(),
    )
    .unwrap();
    receipt.validate().unwrap();
    let scope = StructureReceiptScope {
        owner: owner.clone(),
        source_revision: fixture.facts.source.clone(),
    };
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let runs = StructureRunRepo::new(tx);
            StructureReceiptRepo::new(tx)
                .insert_in_transaction(&scope, &StoredStructureReceipt::Snapshot(receipt.clone()))
                .unwrap();
            if let Some(kind) = native_kind {
                runs.save_checkpoint_in_transaction(
                    owner,
                    &work_key,
                    &persistence_sqlite::repositories::RunCheckpoint {
                        checkpoint_id: receipt.id.clone(),
                        payload: json!({
                            "nativeKind":kind,
                            "reference":{
                                "receiptId":receipt.id,
                                "sourceId":receipt.source_revision.source_id,
                                "outputSha256":receipt.output_sha256,
                            },
                        }),
                    },
                )
                .unwrap();
            }
            runs.transition_activity_in_transaction(
                owner,
                RunActivityUpdate {
                    work_key: &work_key,
                    expected: ActivityState::Running,
                    next: ActivityState::Succeeded,
                    receipt: Some(&receipt.id),
                    failure: None,
                },
            )
            .unwrap();
            Ok(())
        })
        .unwrap();
    (receipt, work_key)
}

fn execution(
    fixture: &mut Fixture,
    version: &AssertionSemanticVersion,
    run_id: &str,
) -> (ExecutionEvidenceLink, SnapshotAnalysisReceipt) {
    let owner = running(&fixture.connection, run_id);
    let source = SourceRevisionRepo::new(&fixture.connection)
        .find_revision(&fixture.facts.source)
        .unwrap()
        .unwrap();
    let subject = ActivitySubject::Source {
        capture: SourceCaptureRef::new(fixture.facts.source.clone(), source.acquisition_id)
            .unwrap(),
    };
    let (receipt, work_key) = metadata_receipt(fixture, &owner, subject);
    let claim = VerificationClaim::new(
        ReceiptRef::from_snapshot(&receipt).unwrap(),
        VerificationKind::MetadataAnalysis,
        EvidenceScope::subject(),
        None,
    )
    .unwrap();
    let link = ExecutionEvidenceLink::new(
        EvidenceRef::assertion(version.identity().clone()).unwrap(),
        run_id,
        work_key,
        receipt.attempt.clone(),
        claim,
    )
    .unwrap();
    (link, receipt)
}

fn metadata_fact(fixture: &Fixture, key: &str) -> AssertionSemanticVersion {
    fixture.facts.fact(key, Confidence::Candidate)
}

fn candidate_object_version(fixture: &Fixture) -> EvidenceRef {
    let native = NativeObjectId::new(
        "metadata-candidate",
        "candidate-observation",
        "recovery-input",
        "case-a",
    )
    .unwrap();
    let version = StorageObjectVersion::new(
        native,
        vec![AcquisitionId("capture-lineage".into())],
        fixture.facts.parent.source_id.clone(),
        fixture.facts.parent.source_id.clone(),
        "metadata-candidate/1".into(),
        "metadata-analysis/1".into(),
        canonical_identity_digest("candidate-mapping", &fixture.facts.parent).unwrap(),
        vec![fixture.facts.parent.clone()],
        vec![NativeVersion::LvmLabel],
        RevisionConsistency::Indeterminate,
        StorageObjectVersionKind::NativeObservation,
    )
    .unwrap();
    let repo = StorageObjectRepo::new(&fixture.connection);
    repo.insert_if_absent(&StorageObjectRecord {
        id: version.storage_object_id.clone(),
        case_id: "case-a".into(),
        object_kind: "lvm_physical_volume".into(),
        name: "Candidate observation".into(),
        identity_state: "candidate".into(),
        status: "discovered".into(),
        provenance_json: "{}".into(),
    })
    .unwrap();
    repo.bind_version("case-a", &version).unwrap();
    EvidenceRef::object_version("case-a", version.id).unwrap()
}

#[test]
fn canonical_version_replay_is_idempotent_and_survives_reopening() {
    let fixture = Fixture::new();
    let version = fixture.facts.fact("native-volume", Confidence::Candidate);
    let first = fixture.publish(&version);
    assert!(first.created && first.head_changed);
    let audit_count = count(&fixture.connection, LineageRows::Ledger);
    let replay = fixture.publish(&version);
    assert!(!replay.created && !replay.head_changed);
    assert_eq!(first.ledger_sequence, replay.ledger_sequence);
    assert_eq!(count(&fixture.connection, LineageRows::Ledger), audit_count);
    let conn = CaseReadSession::open(&fixture.directory.path().join("app.db")).unwrap();
    let repo = EvidenceLineageRepo::new(&conn);
    assert_eq!(
        repo.version("case-a", version.identity().version_id())
            .unwrap()
            .unwrap()
            .version,
        version
    );
    assert!(LedgerRepo::new(&conn).verify(Some("case-a")).unwrap().valid);
}

#[test]
fn new_evaluations_advance_head_conditionally_and_keep_complete_history() {
    let fixture = Fixture::new();
    let first = fixture.facts.fact("native-volume", Confidence::Candidate);
    fixture.publish(&first);
    let second = fixture
        .facts
        .fact("native-volume", Confidence::Corroborated);
    let repo = fixture.repo();
    let result = repo
        .publish(&publication(
            &second,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Version(first.identity()),
        ))
        .unwrap();
    assert!(result.created && result.head_changed);
    let snapshot = repo.snapshot("case-a").unwrap();
    let history = repo
        .history(
            "case-a",
            "native-volume",
            &snapshot,
            LineagePageRequest::default(),
        )
        .unwrap();
    assert_eq!(history.items.len(), 2);
    assert_eq!(history.items[0].version, first);
    assert_eq!(history.items[1].version, second);
    let heads = repo
        .head_history(
            "case-a",
            "native-volume",
            &snapshot,
            LineagePageRequest::default(),
        )
        .unwrap();
    assert_eq!(heads.items.len(), 2);
    assert_eq!(heads.items[1].previous.as_ref(), Some(first.identity()));
    assert_eq!(
        repo.head("case-a", "native-volume")
            .unwrap()
            .unwrap()
            .identity,
        *second.identity()
    );
    let third = fixture.facts.fact("native-volume", Confidence::Conflicted);
    assert!(matches!(
        repo.publish(&publication(
            &third,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Version(first.identity()),
        )),
        Err(LineageRepoError::HeadConflict)
    ));
    assert!(repo
        .version("case-a", third.identity().version_id())
        .unwrap()
        .is_none());
}

#[test]
fn relation_binding_and_body_cannot_be_replaced_using_an_existing_id() {
    let fixture = Fixture::new();
    let version = fixture.facts.fact("native-volume", Confidence::Candidate);
    fixture.publish(&version);
    assert!(matches!(
        fixture.repo().publish(&publication(
            &version,
            LineageRelationKind::Observation,
            HeadExpectation::Preserve,
        )),
        Err(LineageRepoError::Conflict(_))
    ));
    let mut changed = serde_json::to_value(&version).unwrap();
    changed["definition"]["payload"] = json!({"other":"content"});
    assert!(serde_json::from_value::<AssertionSemanticVersion>(changed).is_err());
    assert!(lineage_fixtures::try_replace_version_body(
        &fixture.connection,
        "case-a",
        version.identity().version_id(),
    )
    .is_err());
    assert!(lineage_fixtures::try_replace_all_versions(&fixture.connection).is_err());
    assert_eq!(
        fixture
            .repo()
            .version("case-a", version.identity().version_id())
            .unwrap()
            .unwrap()
            .version,
        version
    );
}

#[test]
fn caller_transaction_rollback_hides_facts_heads_links_intents_and_audit_together() {
    let mut fixture = Fixture::new();
    let version = fixture
        .facts
        .fact("atomic-publication", Confidence::Candidate);
    let projections = [ProjectionRequest {
        projection: "case-graph-v1".into(),
    }];
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    request.projections = &projections;
    with_rollback(&mut fixture.connection, |tx| {
        EvidenceLineageRepo::new(tx).publish_in_transaction(tx, &request)?;
        assert_eq!(count(tx, LineageRows::AssertionVersions), 1);
        Ok(())
    });
    for table in [
        LineageRows::AssertionVersions,
        LineageRows::AssertionHeads,
        LineageRows::AssertionHeadHistory,
        LineageRows::SupportLinks,
        LineageRows::ProjectionIntents,
        LineageRows::Audit,
        LineageRows::Ledger,
        LineageRows::EvidenceRefs,
    ] {
        assert_eq!(count(&fixture.connection, table), 0, "{table:?}");
    }
}

#[test]
fn publication_failure_reverts_its_savepoint_even_if_caller_commits() {
    let mut fixture = Fixture::new();
    let version = fixture.facts.fact("atomic-failure", Confidence::Candidate);
    let projections = [
        ProjectionRequest {
            projection: "case-graph-v1".into(),
        },
        ProjectionRequest {
            projection: "case-graph-v1".into(),
        },
    ];
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    request.projections = &projections;
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            assert!(EvidenceLineageRepo::new(tx)
                .publish_in_transaction(tx, &request)
                .is_err());
            Ok(())
        })
        .unwrap();
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        0
    );
    assert_eq!(count(&fixture.connection, LineageRows::Ledger), 0);
    assert_eq!(
        count(&fixture.connection, LineageRows::ProjectionIntents),
        0
    );
}

#[test]
fn missing_ledger_aborts_publication_instead_of_accepting_an_unaudited_fact() {
    let fixture = Fixture::new();
    lineage_fixtures::drop_ledger(&fixture.connection).unwrap();
    let version = fixture.facts.fact("audited-only", Confidence::Candidate);
    assert!(fixture
        .repo()
        .publish(&publication(
            &version,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        ))
        .is_err());
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        0
    );
    assert_eq!(count(&fixture.connection, LineageRows::Audit), 0);
    assert_eq!(count(&fixture.connection, LineageRows::EvidenceRefs), 0);
}

#[test]
fn cross_case_and_unregistered_sources_are_rejected_by_repository_and_schema() {
    let fixture = Fixture::new();
    let mut foreign = fixture.facts.source.clone();
    foreign.source_id = "source-b".into();
    let version = fact(
        "foreign",
        EvidenceRef::source_revision(foreign.clone()).unwrap(),
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    assert!(matches!(
        fixture.repo().publish(&publication(
            &version,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::Database(
            persistence_sqlite::DbError::System(_)
        ))
    ));
    foreign.source_id = "unknown-source".into();
    let reference = EvidenceRef::source_revision(foreign).unwrap();
    assert!(
        lineage_fixtures::try_insert_unregistered_source_ref(&fixture.connection, &reference)
            .is_err()
    );
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        0
    );
}

#[test]
fn necessary_dependency_cycles_are_rejected_and_control_cycles_remain_queryable() {
    let fixture = Fixture::new();
    let source = EvidenceRef::source_revision(fixture.facts.source.clone()).unwrap();
    let parent = EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap();
    let first = fact(
        "a-to-b",
        source.clone(),
        vec![parent.clone()],
        Confidence::Candidate,
    );
    fixture.publish(&first);
    let reverse = fact(
        "b-to-a",
        parent.clone(),
        vec![source.clone()],
        Confidence::Candidate,
    );
    assert!(matches!(
        fixture.repo().publish(&publication(
            &reverse,
            LineageRelationKind::RequiredInput,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::Binding(_))
    ));
    fixture
        .repo()
        .publish(&publication(
            &reverse,
            LineageRelationKind::DeploymentControl,
            HeadExpectation::Absent,
        ))
        .unwrap();
    let snapshot = fixture.repo().snapshot("case-a").unwrap();
    let links = fixture
        .repo()
        .adjacent(&AdjacencyQuery {
            subject: &parent,
            direction: LineageDirection::Reverse,
            relations: &[LineageRelationKind::DeploymentControl],
            snapshot: &snapshot,
            page: LineagePageRequest::default(),
        })
        .unwrap();
    assert_eq!(links.items.len(), 1);
    assert!(!links.items[0].required);
}

#[test]
fn direct_adjacency_preserves_selected_replica_members_and_required_selection() {
    let fixture = Fixture::new();
    let selected = EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap();
    let alternate = EvidenceRef::source_revision(
        SourceRevisionRepo::new(&fixture.connection)
            .current("case-a", "alternate-a")
            .unwrap()
            .0,
    )
    .unwrap();
    let members = vec![
        SupportMember::new(selected.clone(), "selected", EvidenceScope::subject(), None).unwrap(),
        SupportMember::new(
            alternate.clone(),
            "alternate",
            EvidenceScope::subject(),
            None,
        )
        .unwrap(),
    ];
    let group = SupportGroup::new(
        EvidenceScope::subject(),
        SupportSemantics::SelectedReplica {
            selected: selected.clone(),
            selection_witness_sha256: canonical_identity_digest("selection", &selected).unwrap(),
        },
        members,
    )
    .unwrap();
    let mut definition = fixture
        .facts
        .fact("replicas", Confidence::Candidate)
        .definition()
        .clone();
    definition.fixed_inputs.push(alternate.clone());
    definition.support_groups = vec![group.clone()];
    let version = AssertionSemanticVersion::new(definition).unwrap();
    fixture.publish(&version);
    let snapshot = fixture.repo().snapshot("case-a").unwrap();
    let links = fixture
        .repo()
        .adjacent(&AdjacencyQuery {
            subject: &version.definition().subject,
            direction: LineageDirection::Reverse,
            relations: &[],
            snapshot: &snapshot,
            page: LineagePageRequest::default(),
        })
        .unwrap();
    assert_eq!(links.items.len(), 2);
    assert_eq!(links.items.iter().filter(|link| link.required).count(), 1);
    assert_eq!(
        links.items.iter().find(|link| link.required).unwrap().input,
        selected
    );
    assert_eq!(
        fixture
            .repo()
            .support_group("case-a", &group.canonical_id().unwrap())
            .unwrap(),
        Some(group)
    );
    DataSourceRepo::new(&fixture.connection)
        .delete_cascade_with_audit(&DataSourceId("alternate-a".into()), "{}")
        .unwrap();
    let assertion = EvidenceRef::assertion(version.identity().clone()).unwrap();
    assert!(fixture
        .repo()
        .availability(&assertion)
        .unwrap()
        .is_available());
}

#[test]
fn native_recovery_members_remain_one_joint_group_with_roles_ranges_and_slots() {
    let fixture = Fixture::new();
    let scope = EvidenceScope::bytes(ByteRangeSet::full(16).unwrap()).unwrap();
    let parent = EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap();
    let alternate = EvidenceRef::source_revision(
        SourceRevisionRepo::new(&fixture.connection)
            .current("case-a", "alternate-a")
            .unwrap()
            .0,
    )
    .unwrap();
    let algorithm = domain::structure::NativeAlgorithmRef {
        id: "native-recovery".into(),
        version: "1".into(),
        parameters_sha256: canonical_identity_digest("parameters", &vec![0, 1]).unwrap(),
        version_witness_sha256: canonical_identity_digest("versions", &vec![1, 1]).unwrap(),
    };
    let version_condition = candidate_object_version(&fixture);
    let group = SupportGroup::new(
        scope.clone(),
        SupportSemantics::NativeRecovery {
            algorithm,
            version_conditions: vec![version_condition.object_version_id().unwrap().clone()],
        },
        vec![
            SupportMember::new(parent.clone(), "data", scope.clone(), Some(0)).unwrap(),
            SupportMember::new(alternate.clone(), "parity", scope.clone(), Some(1)).unwrap(),
        ],
    )
    .unwrap();
    let mut definition = fixture
        .facts
        .fact("recovery", Confidence::Candidate)
        .definition()
        .clone();
    definition.fixed_inputs = vec![parent, alternate, version_condition];
    definition.scope = scope;
    definition.support_groups = vec![group.clone()];
    let version = AssertionSemanticVersion::new(definition).unwrap();
    fixture.publish(&version);
    let snapshot = fixture.repo().snapshot("case-a").unwrap();
    let links = fixture
        .repo()
        .adjacent(&AdjacencyQuery {
            subject: &version.definition().subject,
            direction: LineageDirection::Reverse,
            relations: &[LineageRelationKind::NativeRecovery],
            snapshot: &snapshot,
            page: LineagePageRequest::default(),
        })
        .unwrap();
    assert_eq!(links.items.len(), 2);
    let group_id = group.canonical_id().unwrap();
    assert!(links
        .items
        .iter()
        .all(|link| link.required && link.group_id.as_deref() == Some(group_id.as_str())));
    assert_eq!(
        links
            .items
            .iter()
            .map(|link| link.member.as_ref().unwrap().slot().unwrap())
            .collect::<BTreeSet<_>>(),
        BTreeSet::from([0, 1]),
    );
}

#[test]
fn pagination_is_bounded_and_cursors_cannot_change_query_or_snapshot() {
    let fixture = Fixture::new();
    let repo = fixture.repo();
    let first = fixture.facts.fact("history", Confidence::Candidate);
    fixture.publish(&first);
    let second = fixture.facts.fact("history", Confidence::Corroborated);
    repo.publish(&publication(
        &second,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Version(first.identity()),
    ))
    .unwrap();
    let snapshot = repo.snapshot("case-a").unwrap();
    let page = repo
        .history(
            "case-a",
            "history",
            &snapshot,
            LineagePageRequest {
                limit: 1,
                ..LineagePageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(page.items.len(), 1);
    let cursor = page.next.unwrap();
    let third = fixture.facts.fact("history", Confidence::Conflicted);
    repo.publish(&publication(
        &third,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Version(second.identity()),
    ))
    .unwrap();
    let next = repo
        .history(
            "case-a",
            "history",
            &snapshot,
            LineagePageRequest {
                limit: 1,
                cursor: Some(cursor.clone()),
                ..LineagePageRequest::default()
            },
        )
        .unwrap();
    assert_eq!(next.items.len(), 1);
    assert_eq!(next.items[0].version, second);
    assert!(next.next.is_none());
    let newer = repo.snapshot("case-a").unwrap();
    assert!(matches!(
        repo.history(
            "case-a",
            "history",
            &newer,
            LineagePageRequest {
                limit: 1,
                cursor: Some(cursor.clone()),
                ..LineagePageRequest::default()
            }
        ),
        Err(LineageRepoError::InvalidCursor)
    ));
    assert!(matches!(
        repo.history(
            "case-a",
            "other",
            &snapshot,
            LineagePageRequest {
                limit: 1,
                cursor: Some(cursor),
                ..LineagePageRequest::default()
            }
        ),
        Err(LineageRepoError::InvalidCursor)
    ));
    assert!(repo
        .history(
            "case-b",
            "history",
            &snapshot,
            LineagePageRequest::default()
        )
        .is_err());
    assert!(matches!(
        repo.history(
            "case-a",
            "history",
            &snapshot,
            LineagePageRequest {
                max_bytes: 1,
                ..LineagePageRequest::default()
            }
        ),
        Err(LineageRepoError::Limit(_))
    ));
}

#[test]
fn forward_queries_include_independent_consumers_with_stable_historical_high_water() {
    let fixture = Fixture::new();
    fixture.publish(&fixture.facts.fact("consumer-a", Confidence::Candidate));
    fixture.publish(&fixture.facts.fact("consumer-b", Confidence::Candidate));
    let repo = fixture.repo();
    let snapshot = repo.snapshot("case-a").unwrap();
    let subject = EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap();
    let first = repo
        .adjacent(&AdjacencyQuery {
            subject: &subject,
            direction: LineageDirection::Forward,
            relations: &[],
            snapshot: &snapshot,
            page: LineagePageRequest {
                limit: 1,
                ..LineagePageRequest::default()
            },
        })
        .unwrap();
    let cursor = first.next.unwrap();
    fixture.publish(&fixture.facts.fact("consumer-c", Confidence::Candidate));
    let second = repo
        .adjacent(&AdjacencyQuery {
            subject: &subject,
            direction: LineageDirection::Forward,
            relations: &[],
            snapshot: &snapshot,
            page: LineagePageRequest {
                limit: 1,
                cursor: Some(cursor.clone()),
                ..LineagePageRequest::default()
            },
        })
        .unwrap();
    assert_eq!(second.items.len(), 1);
    assert!(second.next.is_none());
    assert_ne!(first.items[0].id, second.items[0].id);
    assert!(matches!(
        repo.adjacent(&AdjacencyQuery {
            subject: &subject,
            direction: LineageDirection::Reverse,
            relations: &[],
            snapshot: &snapshot,
            page: LineagePageRequest {
                limit: 1,
                cursor: Some(cursor),
                ..LineagePageRequest::default()
            },
        }),
        Err(LineageRepoError::InvalidCursor)
    ));
}

#[test]
fn projection_failure_keeps_facts_and_recovers_from_checkpoint_with_a_new_owner() {
    let mut fixture = Fixture::new();
    let version = fixture.facts.fact("projection", Confidence::Candidate);
    let projections = [ProjectionRequest {
        projection: "case-graph-v1".into(),
    }];
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    request.projections = &projections;
    let published = fixture.repo().publish(&request).unwrap();
    let id = &published.projection_intent_ids[0];
    let progress = ProjectionProgress {
        completed_items: 7,
        cursor: Some("page-7".into()),
    };
    let first = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            let first =
                repo.claim_projection_in_transaction(tx, "case-a", id, "worker-a", 1000, 1000)?;
            repo.checkpoint_projection_in_transaction(tx, &first, &progress, 1100, 1000)?;
            repo.finish_projection_in_transaction(
                tx,
                &first,
                &progress,
                1200,
                Some("PROJECTION_IO"),
            )?;
            Ok(first)
        })
        .unwrap();
    assert!(fixture
        .repo()
        .version("case-a", version.identity().version_id())
        .unwrap()
        .is_some());
    assert_eq!(
        fixture
            .repo()
            .projection_intent("case-a", id)
            .unwrap()
            .unwrap()
            .state,
        ProjectionState::Failed
    );
    let complete = ProjectionProgress {
        completed_items: 12,
        cursor: None,
    };
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            let next =
                repo.claim_projection_in_transaction(tx, "case-a", id, "worker-b", 1300, 1000)?;
            assert_eq!(next.attempt_number, 2);
            assert!(matches!(
                repo.checkpoint_projection_in_transaction(tx, &first, &progress, 1400, 1000),
                Err(LineageRepoError::LostProjectionOwner)
            ));
            repo.finish_projection_in_transaction(tx, &next, &complete, 1400, None)?;
            Ok(())
        })
        .unwrap();
    let repo = fixture.repo();
    assert!(repo
        .recoverable_projections("case-a", 1500, 128)
        .unwrap()
        .is_empty());
    assert_eq!(
        repo.projection_intent("case-a", id)
            .unwrap()
            .unwrap()
            .progress,
        complete
    );
    assert!(!repo.publish(&request).unwrap().created);
    assert_eq!(
        count(&fixture.connection, LineageRows::ProjectionIntents),
        1
    );
}

#[test]
fn live_due_projection_lease_renews_at_exact_progress_before_slow_checkpoint() {
    let mut fixture = Fixture::new();
    let version = fixture
        .facts
        .fact("projection-batch-lease", Confidence::Candidate);
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    let projections = [ProjectionRequest {
        projection: "search-v1".into(),
    }];
    request.projections = &projections;
    let result = fixture.repo().publish(&request).unwrap();
    let id = &result.projection_intent_ids[0];
    let progress = ProjectionProgress {
        completed_items: 4,
        cursor: Some("page-4".into()),
    };
    let next = ProjectionProgress {
        completed_items: 5,
        cursor: Some("page-5".into()),
    };
    let claim = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            let claim =
                repo.claim_projection_in_transaction(tx, "case-a", id, "worker-a", 100, 100)?;
            repo.checkpoint_projection_in_transaction(tx, &claim, &progress, 110, 100)?;
            Ok(claim)
        })
        .unwrap();
    let rejected = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            assert!(!repo
                .renew_projection_lease_if_due_in_transaction(tx, &claim, &progress, 159, 100)?);
            let mut old = claim.clone();
            old.attempt_number += 1;
            assert!(!repo
                .renew_projection_lease_if_due_in_transaction(tx, &old, &progress, 202, 100)?);
            assert!(
                !repo.renew_projection_lease_if_due_in_transaction(tx, &claim, &next, 202, 100)?
            );
            assert!(!repo
                .renew_projection_lease_if_due_in_transaction(tx, &claim, &progress, 210, 100)?);
            repo.checkpoint_projection_in_transaction(tx, &claim, &next, 211, 100)
        });
    assert!(matches!(
        rejected,
        Err(LineageRepoError::LostProjectionOwner)
    ));
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            assert!(
                repo.renew_projection_lease_if_due_in_transaction(tx, &claim, &progress, 202, 100)?
            );
            let renewed = repo.projection_intent("case-a", id)?.unwrap();
            assert_eq!(renewed.claim.as_ref(), Some(&claim));
            assert_eq!(renewed.progress, progress);
            assert_eq!(renewed.lease_until_ms, Some(302));
            repo.checkpoint_projection_in_transaction(tx, &claim, &next, 211, 100)
        })
        .unwrap();
    assert_eq!(
        fixture
            .repo()
            .projection_intent("case-a", id)
            .unwrap()
            .unwrap()
            .progress,
        next
    );
}

#[test]
fn expired_projection_leases_recover_without_losing_progress_or_allowing_old_owner() {
    let mut fixture = Fixture::new();
    let version = fixture
        .facts
        .fact("projection-recovery", Confidence::Candidate);
    let projections = [ProjectionRequest {
        projection: "search-v1".into(),
    }];
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    request.projections = &projections;
    let result = fixture.repo().publish(&request).unwrap();
    let id = &result.projection_intent_ids[0];
    let progress = ProjectionProgress {
        completed_items: 4,
        cursor: Some("page-4".into()),
    };
    let old = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            let old =
                repo.claim_projection_in_transaction(tx, "case-a", id, "worker-a", 100, 100)?;
            repo.checkpoint_projection_in_transaction(tx, &old, &progress, 110, 100)?;
            Ok(old)
        })
        .unwrap();
    assert!(fixture
        .repo()
        .recoverable_projections("case-a", 209, 128)
        .unwrap()
        .is_empty());
    assert_eq!(
        fixture
            .repo()
            .recoverable_projections("case-a", 210, 128)
            .unwrap()
            .len(),
        1
    );
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            assert_eq!(
                repo.recover_expired_projections_in_transaction(tx, "case-a", 210, 128)?,
                vec![id.clone()]
            );
            let new =
                repo.claim_projection_in_transaction(tx, "case-a", id, "worker-b", 211, 100)?;
            assert_eq!(new.attempt_number, 2);
            assert_eq!(
                repo.projection_intent("case-a", id)?.unwrap().progress,
                progress
            );
            assert!(matches!(
                repo.finish_projection_in_transaction(
                    tx,
                    &old,
                    &ProjectionProgress {
                        completed_items: 5,
                        cursor: None
                    },
                    212,
                    None
                ),
                Err(LineageRepoError::LostProjectionOwner)
            ));
            Ok(())
        })
        .unwrap();
}

#[test]
fn repeated_metadata_executions_add_links_without_duplicating_semantic_facts() {
    let mut fixture = Fixture::new();
    let version = metadata_fact(&fixture, "repeat-analysis");
    fixture.publish(&version);
    let (first, receipt) = execution(&mut fixture, &version, "validation-a");
    {
        let repo = fixture.repo();
        assert!(repo.record_execution(&first, "system").unwrap());
        assert!(!repo.record_execution(&first, "system").unwrap());
    }
    let (second, _) = execution(&mut fixture, &version, "validation-b");
    let repo = fixture.repo();
    assert!(repo.record_execution(&second, "system").unwrap());
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        1
    );
    assert_eq!(count(&fixture.connection, LineageRows::ExecutionLinks), 2);
    let snapshot = repo.snapshot("case-a").unwrap();
    let executions = repo
        .executions(first.subject(), &snapshot, LineagePageRequest::default())
        .unwrap();
    assert_eq!(executions.items.len(), 2);
    assert_eq!(
        repo.native_receipt(first.verification().receipt()).unwrap(),
        StoredStructureReceipt::Snapshot(receipt)
    );
    assert_eq!(
        repo.version("case-a", version.identity().version_id())
            .unwrap()
            .unwrap()
            .version
            .definition()
            .confidence,
        Confidence::Candidate
    );
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn execution_rejects_wrong_generation_owner_target_policy_and_scope() {
    let mut fixture = Fixture::new();
    let version = metadata_fact(&fixture, "bound-analysis");
    fixture.publish(&version);
    let (valid, receipt) = execution(&mut fixture, &version, "bound-validation");
    let repo = fixture.repo();
    let wrong_generation = ReceiptRef::new(
        ReceiptKind::SnapshotAnalysis,
        GenerationRef::new(fixture.facts.source.clone(), "unapproved-generation").unwrap(),
        receipt.id.clone(),
    )
    .unwrap();
    assert!(repo.record_receipt(&wrong_generation).is_err());
    let wrong_attempt = ExecutionEvidenceLink::new(
        valid.subject().clone(),
        valid.run_id(),
        valid.work_key(),
        StructureAttemptRef {
            owner: "wrong-owner".into(),
            ..valid.attempt().clone()
        },
        valid.verification().clone(),
    )
    .unwrap();
    assert!(repo.record_execution(&wrong_attempt, "system").is_err());
    let wrong_target = ExecutionEvidenceLink::new(
        EvidenceRef::target(
            valid.verification().receipt().generation().clone(),
            "different-target",
        )
        .unwrap(),
        valid.run_id(),
        valid.work_key(),
        valid.attempt().clone(),
        valid.verification().clone(),
    )
    .unwrap();
    assert!(repo.record_execution(&wrong_target, "system").is_err());
    let mut definition = version.definition().clone();
    definition.logical_key = "wrong-policy".into();
    definition.policy_version = "different-policy".into();
    let changed = AssertionSemanticVersion::new(definition).unwrap();
    fixture.publish(&changed);
    let wrong_policy = ExecutionEvidenceLink::new(
        EvidenceRef::assertion(changed.identity().clone()).unwrap(),
        valid.run_id(),
        valid.work_key(),
        valid.attempt().clone(),
        valid.verification().clone(),
    )
    .unwrap();
    assert!(repo.record_execution(&wrong_policy, "system").is_err());
    let claim = VerificationClaim::new(
        valid.verification().receipt().clone(),
        VerificationKind::MetadataAnalysis,
        EvidenceScope::bytes(ByteRangeSet::full(1).unwrap()).unwrap(),
        None,
    )
    .unwrap();
    let wrong_scope = ExecutionEvidenceLink::new(
        valid.subject().clone(),
        valid.run_id(),
        valid.work_key(),
        valid.attempt().clone(),
        claim,
    )
    .unwrap();
    assert!(repo.record_execution(&wrong_scope, "system").is_err());
    assert_eq!(count(&fixture.connection, LineageRows::ExecutionLinks), 0);
    repo.record_execution(&valid, "system").unwrap();
}

#[test]
fn source_metadata_activity_cannot_certify_a_target_with_its_source_identity() {
    let mut fixture = Fixture::new();
    let version = metadata_fact(&fixture, "source-subject-binding");
    fixture.publish(&version);
    let (valid, receipt) = execution(&mut fixture, &version, "source-subject-execution");
    let repo = fixture.repo();
    repo.record_receipt(valid.verification().receipt()).unwrap();
    let target = EvidenceRef::target(
        valid.verification().receipt().generation().clone(),
        receipt.target_id.clone(),
    )
    .unwrap();
    let target_link = ExecutionEvidenceLink::new(
        target.clone(),
        valid.run_id(),
        valid.work_key(),
        valid.attempt().clone(),
        valid.verification().clone(),
    )
    .unwrap();
    assert!(matches!(
        repo.record_execution(&target_link, "system"),
        Err(LineageRepoError::Binding(
            "target execution requires a target activity"
        ))
    ));
    let target_fact = fact(
        "target-subject-binding",
        target,
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    fixture.publish(&target_fact);
    let target_assertion = ExecutionEvidenceLink::new(
        EvidenceRef::assertion(target_fact.identity().clone()).unwrap(),
        valid.run_id(),
        valid.work_key(),
        valid.attempt().clone(),
        valid.verification().clone(),
    )
    .unwrap();
    assert!(matches!(
        repo.record_execution(&target_assertion, "system"),
        Err(LineageRepoError::Binding(
            "target assertion requires a target activity"
        ))
    ));
    assert_eq!(count(&fixture.connection, LineageRows::ExecutionLinks), 0);
    repo.record_execution(&valid, "system").unwrap();
    assert_eq!(count(&fixture.connection, LineageRows::ExecutionLinks), 1);
}

#[test]
fn target_metadata_activity_keeps_its_explicit_selector_execution_binding() {
    let mut fixture = Fixture::new();
    let owner = running(&fixture.connection, "target-metadata");
    let target = TargetSelector::Block {
        view_id: "registered-source-a".into(),
        range: ByteRange::new(0, 1).unwrap(),
    };
    let (receipt, work_key) = metadata_receipt(
        &mut fixture,
        &owner,
        ActivitySubject::Target {
            selector: target.clone(),
        },
    );
    let reference = ReceiptRef::from_snapshot(&receipt).unwrap();
    let repo = fixture.repo();
    repo.record_receipt(&reference).unwrap();
    let version = fact(
        "target-metadata",
        EvidenceRef::target(reference.generation().clone(), target.identity().unwrap()).unwrap(),
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    fixture.publish(&version);
    let link = ExecutionEvidenceLink::new(
        EvidenceRef::assertion(version.identity().clone()).unwrap(),
        owner.key.run_id,
        work_key,
        receipt.attempt,
        VerificationClaim::new(
            reference,
            VerificationKind::MetadataAnalysis,
            EvidenceScope::subject(),
            None,
        )
        .unwrap(),
    )
    .unwrap();
    repo.record_execution(&link, "system").unwrap();
    assert_eq!(count(&fixture.connection, LineageRows::ExecutionLinks), 1);
}

#[test]
fn new_generation_references_require_an_existing_exact_native_receipt() {
    let fixture = Fixture::new();
    let generation = GenerationRef::new(fixture.facts.source.clone(), "unapproved").unwrap();
    let target = EvidenceRef::target(generation, "target-a").unwrap();
    let version = fact(
        "unapproved",
        target,
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    assert!(matches!(
        fixture.repo().publish(&publication(
            &version,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::Binding(_))
    ));
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        0
    );
}

#[test]
fn deleting_a_real_source_preserves_versioned_facts_links_native_receipts_and_fixed_references() {
    let mut fixture = Fixture::new();
    let version = metadata_fact(&fixture, "source-retirement");
    fixture.publish(&version);
    let (link, receipt) = execution(&mut fixture, &version, "before-retirement");
    let repo = fixture.repo();
    repo.record_execution(&link, "system").unwrap();
    let before = repo.snapshot("case-a").unwrap();
    let body = repo
        .version("case-a", version.identity().version_id())
        .unwrap()
        .unwrap();
    let reference = repo
        .reference(
            "case-a",
            &version.definition().subject.canonical_id().unwrap(),
        )
        .unwrap();
    DataSourceRepo::new(&fixture.connection)
        .delete_cascade_with_audit(&DataSourceId(fixture.facts.source.source_id.clone()), "{}")
        .unwrap();
    assert_eq!(
        lineage_fixtures::source_revision_count(
            &fixture.connection,
            "case-a",
            &fixture.facts.source.source_id,
        )
        .unwrap(),
        0
    );
    assert_eq!(
        repo.version("case-a", version.identity().version_id())
            .unwrap(),
        Some(body)
    );
    assert_eq!(
        repo.reference(
            "case-a",
            &version.definition().subject.canonical_id().unwrap()
        )
        .unwrap(),
        reference
    );
    assert_eq!(
        repo.execution_link("case-a", link.id()).unwrap(),
        Some(link.clone())
    );
    assert_eq!(
        repo.native_receipt(link.verification().receipt()).unwrap(),
        StoredStructureReceipt::Snapshot(receipt)
    );
    let availability = repo.availability(link.subject()).unwrap();
    assert!(!availability.is_available());
    assert!(availability
        .gaps()
        .iter()
        .any(|gap| gap.reason() == UnavailableReason::SourceDeleted));
    assert_eq!(
        repo.executions(link.subject(), &before, LineagePageRequest::default())
            .unwrap()
            .items
            .len(),
        1
    );
    assert!(
        !repo
            .publish(&publication(
                &version,
                LineageRelationKind::ContentDependency,
                HeadExpectation::Absent,
            ))
            .unwrap()
            .created
    );
    let new = fixture
        .facts
        .fact("after-retirement", Confidence::Candidate);
    assert!(repo
        .publish(&publication(
            &new,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        ))
        .is_err());
}

#[test]
fn revision_changes_keep_history_and_reject_new_publications_with_stale_fixed_inputs() {
    let fixture = Fixture::new();
    let version = fixture
        .facts
        .fact("revision-history", Confidence::Candidate);
    fixture.publish(&version);
    SourceRevisionRepo::new(&fixture.connection)
        .bind(
            "case-a",
            "parent-a",
            &content(b"replacement capture bytes"),
            true,
        )
        .unwrap();
    let repo = fixture.repo();
    let reference = EvidenceRef::assertion(version.identity().clone()).unwrap();
    let available = repo.availability(&reference).unwrap();
    assert!(available
        .gaps()
        .iter()
        .any(|gap| gap.reason() == UnavailableReason::RevisionChanged));
    let changed = fixture
        .facts
        .fact("new-stale-consumer", Confidence::Candidate);
    assert!(matches!(
        repo.publish(&publication(
            &changed,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::StaleRevision)
    ));
    assert_eq!(
        repo.version("case-a", version.identity().version_id())
            .unwrap()
            .unwrap()
            .version,
        version
    );
}

#[test]
fn object_version_parent_changes_invalidate_indirect_assertions_and_keep_history() {
    let fixture = Fixture::new();
    let object = candidate_object_version(&fixture);
    let object_id = object.object_version_id().unwrap();
    let stored_object = StorageObjectRepo::new(&fixture.connection)
        .version_by_id("case-a", &object_id.0)
        .unwrap()
        .unwrap();
    assert_eq!(
        stored_object.parent_source_revisions,
        vec![fixture.facts.parent.clone()]
    );
    let independent = SourceRevisionRepo::new(&fixture.connection)
        .current("case-a", "alternate-a")
        .unwrap()
        .0;
    let subject = EvidenceRef::source_revision(independent).unwrap();
    let direct = fact(
        "object-parent-consumer",
        subject.clone(),
        vec![object.clone()],
        Confidence::Candidate,
    );
    fixture.publish(&direct);
    let direct_ref = EvidenceRef::assertion(direct.identity().clone()).unwrap();
    let indirect = fact(
        "indirect-object-parent-consumer",
        subject.clone(),
        vec![direct_ref.clone()],
        Confidence::Candidate,
    );
    fixture.publish(&indirect);
    let indirect_ref = EvidenceRef::assertion(indirect.identity().clone()).unwrap();
    let repo = fixture.repo();
    for reference in [&object, &direct_ref, &indirect_ref] {
        assert!(repo.availability(reference).unwrap().is_available());
    }
    let snapshot = repo.snapshot("case-a").unwrap();
    let ledger_count = count(&fixture.connection, LineageRows::Ledger);
    let references = count(&fixture.connection, LineageRows::EvidenceRefs);
    let path = fixture.directory.path().join("parent-a.raw");
    std::fs::write(&path, b"replacement physical parent bytes").unwrap();
    let bytes = std::fs::read(&path).unwrap();
    let replacement = SourceRevisionRepo::new(&fixture.connection)
        .bind("case-a", "parent-a", &content(&bytes), true)
        .unwrap();
    assert_eq!(replacement.revision, fixture.facts.parent.revision + 1);
    let parent = EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap();
    for reference in [&object, &direct_ref, &indirect_ref] {
        let available = repo.availability(reference).unwrap();
        assert!(!available.is_available());
        assert_eq!(available.gaps().len(), 1);
        assert_eq!(available.gaps()[0].subject(), &parent);
        assert_eq!(
            available.gaps()[0].reason(),
            UnavailableReason::RevisionChanged
        );
    }
    assert!(repo.availability(&subject).unwrap().is_available());
    let downstream = fact(
        "new-indirect-object-parent-consumer",
        subject,
        vec![indirect_ref],
        Confidence::Candidate,
    );
    assert!(matches!(
        repo.publish(&publication(
            &downstream,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::StaleRevision)
    ));
    assert!(repo
        .version("case-a", downstream.identity().version_id())
        .unwrap()
        .is_none());
    assert!(repo
        .head("case-a", downstream.identity().logical_key())
        .unwrap()
        .is_none());
    assert_eq!(
        count(&fixture.connection, LineageRows::Ledger),
        ledger_count
    );
    assert_eq!(
        count(&fixture.connection, LineageRows::EvidenceRefs),
        references
    );
    let reopened = CaseReadSession::open(&fixture.directory.path().join("app.db")).unwrap();
    let history = EvidenceLineageRepo::new(&reopened);
    assert_eq!(
        StorageObjectRepo::new(&reopened)
            .version_by_id("case-a", &object_id.0)
            .unwrap(),
        Some(stored_object)
    );
    for version in [&direct, &indirect] {
        let saved = history
            .version("case-a", version.identity().version_id())
            .unwrap()
            .unwrap();
        assert_eq!(&saved.version, version);
        let page = history
            .history(
                "case-a",
                version.identity().logical_key(),
                &snapshot,
                LineagePageRequest::default(),
            )
            .unwrap();
        assert_eq!(page.items, vec![saved]);
        assert_eq!(
            history
                .head("case-a", version.identity().logical_key())
                .unwrap()
                .unwrap()
                .identity,
            *version.identity()
        );
    }
}

#[test]
fn downstream_failure_keeps_already_published_independent_structure_facts() {
    let fixture = Fixture::new();
    let upstream = fixture
        .facts
        .fact("native-structure", Confidence::Candidate);
    fixture.publish(&upstream);
    let inputs = vec![EvidenceRef::source_revision(SourceRevisionRef {
        source_id: "missing-filesystem-source".into(),
        ..fixture.facts.parent.clone()
    })
    .unwrap()];
    let downstream = fact(
        "filesystem",
        upstream.definition().subject.clone(),
        inputs,
        Confidence::Candidate,
    );
    assert!(fixture
        .repo()
        .publish(&publication(
            &downstream,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        ))
        .is_err());
    assert_eq!(
        count(&fixture.connection, LineageRows::AssertionVersions),
        1
    );
    assert_eq!(
        fixture
            .repo()
            .head("case-a", "native-structure")
            .unwrap()
            .unwrap()
            .identity,
        *upstream.identity()
    );
}

#[test]
fn complete_case_deletion_cascades_lineage_without_blocking_existing_delete_path() {
    let mut fixture = Fixture::new();
    let version = metadata_fact(&fixture, "case-removal");
    let projections = [ProjectionRequest {
        projection: "case-graph-v1".into(),
    }];
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    request.projections = &projections;
    fixture.repo().publish(&request).unwrap();
    let (link, _) = execution(&mut fixture, &version, "case-removal-run");
    fixture.repo().record_execution(&link, "system").unwrap();
    CaseRepo::new(&fixture.connection)
        .delete(&CaseId("case-a".into()))
        .unwrap();
    for table in [
        LineageRows::AssertionVersions,
        LineageRows::AssertionHeads,
        LineageRows::AssertionHeadHistory,
        LineageRows::SupportLinks,
        LineageRows::GenerationReceipts,
        LineageRows::EvidenceRefs,
        LineageRows::ExecutionLinks,
        LineageRows::SupportGroups,
        LineageRows::ProjectionIntents,
    ] {
        assert_eq!(count(&fixture.connection, table), 0, "{table:?}");
    }
    assert!(CaseRepo::new(&fixture.connection)
        .find_by_id(&CaseId("case-b".into()))
        .unwrap()
        .is_some());
}

#[test]
fn projection_page_mutation_and_completion_share_the_callers_transaction() {
    let mut fixture = Fixture::new();
    let version = fixture
        .facts
        .fact("projection-atomic-page", Confidence::Candidate);
    let projections = [ProjectionRequest {
        projection: "case-graph-v1".into(),
    }];
    let mut request = publication(
        &version,
        LineageRelationKind::ContentDependency,
        HeadExpectation::Absent,
    );
    request.projections = &projections;
    let result = fixture.repo().publish(&request).unwrap();
    let id = &result.projection_intent_ids[0];
    let claim = fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            EvidenceLineageRepo::new(tx).claim_projection_in_transaction(
                tx,
                "case-a",
                id,
                "projector",
                100,
                1000,
            )
        })
        .unwrap();
    let progress = ProjectionProgress {
        completed_items: 1,
        cursor: None,
    };
    with_rollback(&mut fixture.connection, |tx| {
        let cases = CaseRepo::new(tx);
        let mut case = cases.find_by_id(&CaseId("case-a".into()))?.unwrap();
        case.notes = Some("projected value".into());
        cases.update(&case)?;
        EvidenceLineageRepo::new(tx)
            .finish_projection_in_transaction(tx, &claim, &progress, 200, None)?;
        Ok(())
    });
    assert_eq!(
        fixture
            .repo()
            .projection_intent("case-a", id)
            .unwrap()
            .unwrap()
            .state,
        ProjectionState::Running
    );
    let notes = CaseRepo::new(&fixture.connection)
        .find_by_id(&CaseId("case-a".into()))
        .unwrap()
        .unwrap()
        .notes;
    assert!(notes.is_none());
    fixture
        .connection
        .with_immediate_tx::<_, LineageRepoError>(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            repo.finish_projection_in_transaction(tx, &claim, &progress, 201, None)?;
            repo.finish_projection_in_transaction(tx, &claim, &progress, 202, None)?;
            Ok(())
        })
        .unwrap();
    assert_eq!(
        fixture
            .repo()
            .projection_intent("case-a", id)
            .unwrap()
            .unwrap()
            .state,
        ProjectionState::Completed
    );
}

#[test]
fn published_semantic_confidence_and_ledger_consistency_are_independent() {
    let fixture = Fixture::new();
    let version = fixture
        .facts
        .fact("ledger-validation", Confidence::Candidate);
    fixture.publish(&version);
    assert!(
        LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
    lineage_fixtures::corrupt_ledger_details(&fixture.connection, "case-a", 1).unwrap();
    assert!(
        !LedgerRepo::new(&fixture.connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
    let stored = fixture
        .repo()
        .version("case-a", version.identity().version_id())
        .unwrap()
        .unwrap();
    assert_eq!(
        stored.version.definition().confidence,
        Confidence::Candidate
    );
}

#[test]
fn unchanged_scope_cannot_hide_a_different_generation_receipt_binding() {
    let mut fixture = Fixture::new();
    let owner = running(&fixture.connection, "generation-check");
    let (receipt, _) = metadata_receipt(
        &mut fixture,
        &owner,
        ActivitySubject::Target {
            selector: TargetSelector::Block {
                view_id: "registered-source-a".into(),
                range: ByteRange::new(0, 1).unwrap(),
            },
        },
    );
    let native_ref = ReceiptRef::from_snapshot(&receipt).unwrap();
    fixture.repo().record_receipt(&native_ref).unwrap();
    let target =
        EvidenceRef::target(native_ref.generation().clone(), receipt.target_id.clone()).unwrap();
    let version = fact(
        "generation-target",
        target,
        vec![EvidenceRef::source_revision(fixture.facts.parent.clone()).unwrap()],
        Confidence::Candidate,
    );
    fixture.publish(&version);
    let mut modified = version.definition().clone();
    modified.logical_key = "wrong-target-generation".into();
    modified.subject = EvidenceRef::target(
        GenerationRef::new(fixture.facts.source.clone(), "other-generation").unwrap(),
        receipt.target_id,
    )
    .unwrap();
    let other = AssertionSemanticVersion::new(modified).unwrap();
    assert!(matches!(
        fixture.repo().publish(&publication(
            &other,
            LineageRelationKind::ContentDependency,
            HeadExpectation::Absent,
        )),
        Err(LineageRepoError::Binding(_))
    ));
    assert_eq!(
        count(&fixture.connection, LineageRows::GenerationReceipts),
        1
    );
}
