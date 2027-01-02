use std::{
    collections::BTreeSet,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};

use chrono::Utc;
use domain::{
    evidence_lineage::{
        Confidence, EvidenceRef, EvidenceScope, LineageRelationKind, ReceiptRef, SupportGroup,
        SupportMember, SupportSemantics, VerificationKind,
    },
    structure::{
        canonical_blake3, AcquisitionId, ActivityState, ActivitySubject, OrderingRequirement,
        ReadPriority, RunKey, RunOwner, RunRequestEnvelope, RunState, SnapshotAnalysisReceipt,
        SourceCaptureRef, SourceRevisionContent, SourceRevisionRef, StructureAttemptRef,
        StructureResourcePolicy, WorkIdentity,
    },
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_source::analysis_results::{
    write_analysis_result_with_scope, AnalysisResultError, AnalysisResultScope, SourcePageStorage,
};
use persistence_sqlite::repositories::ActivityRecord;
use persistence_sqlite::repositories::AssertionPublication;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::HeadExpectation;
use persistence_sqlite::repositories::LedgerRepo;
use persistence_sqlite::repositories::LineageRepoError;
use persistence_sqlite::repositories::ProjectionRequest;
use persistence_sqlite::repositories::RunActivityRegistration;
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureReceiptScope;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::repositories::MAX_LINEAGE_RECORD_BYTES;
use persistence_sqlite::CaseWriteSession;
use serde_json::json;
use source_kernel::resources::ResourceError;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;

use super::super::{
    definition::{self, Fact},
    drain,
    manifest::PROJECTION,
    page_writer::PageWriter,
    pages::{LineageBinding, LineageOrigin, LineageVerification},
    publication, LineagePublicationError, PreparedLineage, RecoveredLineage,
};

struct PipelineScenario {
    dir: tempfile::TempDir,
    conn: CaseWriteSession,
    source: SourceRevisionRef,
    recovered: RecoveredLineage,
    total_facts: usize,
}

fn rev_content(bytes: &[u8], metadata_identity: Option<String>) -> SourceRevisionContent {
    SourceRevisionContent::captured(
        AcquisitionId("acq-pipeline".into()),
        bytes.len() as u64,
        metadata_identity,
        infrastructure::hashing::sha256_bytes(bytes),
    )
}

fn default_policy(cpu: u32, page_rows: u32, page_bytes: u64) -> StructureResourcePolicy {
    StructureResourcePolicy {
        bytes: 64 * 1024 * 1024,
        readers: 2,
        handles: 64,
        cpu,
        io_domains: 1,
        priority: ReadPriority::Normal,
        deadline_unix_ms: None,
        active_work_items: 32,
        page_rows,
        page_bytes,
    }
}

fn test_pool(cpu: u64, workers: u64, bytes: u64) -> ResourcePool {
    ResourcePool::new(Resources {
        bytes,
        metadata: bytes,
        readers: 4,
        handles: 64,
        workers,
        cpu,
        catalogs: 16,
        io_domains: 4,
    })
}

fn build_scenario(
    name: &str,
    policy: StructureResourcePolicy,
    fact_count: usize,
    oversized_first_fact: bool,
) -> PipelineScenario {
    build_scenario_with_snapshot(name, policy, fact_count, oversized_first_fact, false)
}

fn build_scenario_with_snapshot(
    name: &str,
    policy: StructureResourcePolicy,
    fact_count: usize,
    oversized_first_fact: bool,
    recoverable_snapshot: bool,
) -> PipelineScenario {
    let dir = tempfile::tempdir().unwrap();
    let mut conn =
        persistence_sqlite::CaseWriteSession::open_or_create(&dir.path().join("app.db")).unwrap();
    conn.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&conn, "case-a", "Pipeline").unwrap();
    let raw_path = dir.path().join("source-a.raw");
    let raw_bytes = b"actual immutable evidence bytes for pipeline";
    std::fs::write(&raw_path, raw_bytes).unwrap();
    let case_id = CaseId("case-a".into());
    // Revision leases are process-wide by case/source IDs, not by the fixture's DB path.
    // Keep independent scenarios isolated while preserving deterministic IDs within one scenario.
    let source_id = format!("lineage-fixture-{name}");
    let data_source = DataSource {
        id: DataSourceId(source_id.clone()),
        name: "source-a".into(),
        kind: DataSourceKind::Raw,
        source_path: raw_path.clone(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage(&source_id, None, None);
    storage.import_state = "ready".into();
    DataSourceRepo::new(&conn)
        .insert_with_storage(&case_id, &data_source, &storage)
        .unwrap();
    let control = persistence_source::control::open_source_db(dir.path(), &data_source.id).unwrap();
    persistence_source::repositories::DataSourceRepo::new(&control)
        .upsert_source_local_metadata(&case_id, &data_source)
        .unwrap();
    let captured = evidence_access::source_runtime::capture_source_content(
        &raw_path,
        &DataSourceKind::Raw,
        &AtomicBool::new(false),
    )
    .unwrap();
    let revisions = SourceRevisionRepo::new(&conn);
    revisions
        .bind(
            "case-a",
            &source_id,
            &rev_content(raw_bytes, Some(captured.metadata_identity())),
            false,
        )
        .unwrap();
    let source = revisions.current("case-a", &source_id).unwrap().0;
    evidence_access::source_runtime::persist_registered_content(&control, &source, &captured)
        .unwrap();

    let owner = RunOwner {
        key: RunKey {
            case_id: "case-a".into(),
            run_id: format!("run-{name}"),
        },
        attempt_id: format!("attempt-{name}"),
        owner_id: "pipeline-owner".into(),
    };
    let submission = domain::structure::StructureSubmission {
        case_id: "case-a".into(),
        inputs: vec![domain::structure::StructureInputRef::Registered {
            capture: SourceCaptureRef::new(source.clone(), AcquisitionId("acq-pipeline".into()))
                .unwrap(),
        }],
        targets: vec![],
        version_selection: domain::structure::VersionSelection::Current,
        goals: BTreeSet::from([domain::structure::StructureGoal::Inventory]),
        analysis_profiles: BTreeSet::new(),
        adapter_hints: BTreeSet::new(),
        import_options: None,
        resource_policy: policy.clone(),
    };
    let run_repo = StructureRunRepo::new(&conn);
    run_repo
        .create(&RunRegistration {
            owner: owner.clone(),
            client_request_key: format!("req-{name}"),
            request: RunRequestEnvelope::from_json(
                "structure-submission-v1",
                submission.fingerprint().unwrap(),
                &serde_json::to_string(&submission).unwrap(),
            )
            .unwrap(),
            engine_version: "structure-runtime/3".into(),
            policy_version: "structure-production/1".into(),
            job_id: None,
        })
        .unwrap();
    run_repo
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();

    let attempt = StructureAttemptRef {
        attempt_id: owner.attempt_id.clone(),
        owner: owner.owner_id.clone(),
    };
    let capture =
        SourceCaptureRef::new(source.clone(), AcquisitionId("acq-pipeline".into())).unwrap();
    let subject = ActivitySubject::Source { capture };
    let work = WorkIdentity {
        operation_id: "inspect-registered-metadata".into(),
        adapter_id: "source-revision-metadata".into(),
        adapter_version: "1".into(),
        goal_id: "metadata-analysis".into(),
        input_capability_versions: BTreeSet::from(["source-a-metadata@1".into()]),
        selector_blake3: subject.selector_digest().unwrap(),
        version_witness_blake3: canonical_blake3("metadata-version", &source).unwrap(),
        scope_witness_digest: canonical_blake3("metadata-scope", &source).unwrap(),
        ordering: OrderingRequirement::Unordered,
        policy_version: "metadata-analysis/1".into(),
    };
    let work_key = work.key().unwrap();
    let definition = json!({
        "work": work,
        "subject": subject,
        "dependencies": [],
        "requestedCoverage": null,
        "parameters": null,
    });
    let definition_blake3 =
        canonical_blake3("structure-activity-definition-v1", &definition).unwrap();
    let activity = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: "case-a".into(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work_key.clone(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_blake3: definition_blake3.clone(),
            input_capability_ids: work.input_capability_versions.clone(),
            target_id: subject.identity().unwrap(),
            state: ActivityState::Pending,
            output_receipt: None,
            failure: None,
        },
        definition,
        dependencies: BTreeSet::new(),
    };
    run_repo
        .register_activities(&owner, std::slice::from_ref(&activity))
        .unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        run_repo
            .transition_activity(
                &owner,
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

    let snapshot_payload = json!({ "kind": "pipeline", "facts": fact_count });
    let snapshot_sha256 =
        infrastructure::hashing::sha256_bytes(&serde_json::to_vec(&snapshot_payload).unwrap());
    let dependencies = SourceRevisionRepo::new(&conn)
        .dependency_revisions(&source)
        .unwrap();
    let receipt = SnapshotAnalysisReceipt::new(
        source.clone(),
        dependencies.clone(),
        subject.identity().unwrap(),
        work.input_capability_versions,
        format!("pipeline-gen-{}", owner.attempt_id),
        canonical_blake3("source-read-scope-v1", &dependencies).unwrap(),
        snapshot_sha256,
        attempt,
        "source-revision-metadata".into(),
        "metadata-analysis/1".into(),
    )
    .unwrap();
    receipt.validate().unwrap();
    let reference = write_analysis_result_with_scope(
        dir.path(),
        &receipt,
        &snapshot_payload,
        AnalysisResultScope::VerifiedPhysical,
    )
    .unwrap();
    let profile = "source-revision-metadata";
    let snapshot = recoverable_snapshot.then(|| {
        persistence_sqlite::repositories::SnapshotExecutionEvidence::analysis(
            &receipt,
            profile,
            &snapshot_payload,
        )
        .unwrap()
    });
    let output_checkpoint = recoverable_snapshot.then(|| persistence_sqlite::repositories::RunCheckpoint {
        checkpoint_id: receipt.id.clone(),
        payload: json!({"nativeKind": null, "analysisProfile": profile, "reference": reference}),
    });
    let receipt_ref = ReceiptRef::from_snapshot(&receipt).unwrap();
    let binding = LineageBinding {
        owner: owner.clone(),
        work_key: work_key.clone(),
        definition_blake3,
        receipt: receipt_ref.clone(),
        parser_id: "source-revision-metadata".into(),
        parser_version: "1".into(),
        policy_version: receipt.policy_version.clone(),
    };
    let origin = LineageOrigin::Snapshot {
        reference,
        scope: AnalysisResultScope::VerifiedPhysical,
        native_kind: None,
        analysis_profile: recoverable_snapshot.then(|| profile.to_owned()),
    };
    let verification = LineageVerification {
        kind: VerificationKind::MetadataAnalysis,
        scope: EvidenceScope::subject(),
        coverage: None,
    };
    let cancel = AtomicBool::new(false);
    let mut writer =
        PageWriter::new(binding.clone(), origin, verification, &policy, &cancel).unwrap();
    let native = SourcePageStorage::open(
        dir.path(),
        &source,
        AnalysisResultScope::VerifiedPhysical,
        &receipt.attempt,
    )
    .unwrap();
    for idx in 0..fact_count {
        let mut payload = json!({
            "index": idx,
            "escaped": format!("quote \" slash \\ nl \n tab \t ctrl \u{0008}\u{001f} 中文日本語 🚀 #{idx}"),
        });
        if oversized_first_fact && idx == 0 {
            payload["oversized"] = json!("X".repeat(MAX_LINEAGE_RECORD_BYTES + 4096));
        }
        let support_groups = if idx % 7 == 0 {
            vec![SupportGroup::new(
                EvidenceScope::subject(),
                SupportSemantics::AllRequired,
                vec![SupportMember::new(
                    EvidenceRef::source_revision(source.clone()).unwrap(),
                    "primary",
                    EvidenceScope::subject(),
                    None,
                )
                .unwrap()],
            )
            .unwrap()]
        } else {
            vec![]
        };
        let encoded = definition::prepare(
            &binding,
            Fact {
                subject: EvidenceRef::source_revision(source.clone()).unwrap(),
                predicate: "pipeline-fact",
                native_identity: Some(format!("fact-{idx:04}")),
                scope: EvidenceScope::subject(),
                inputs: vec![EvidenceRef::source_revision(source.clone()).unwrap()],
                support_groups,
                native_versions: vec![],
                confidence: Confidence::Corroborated,
                rule: "pipeline-rule-v1",
                relation: LineageRelationKind::Observation,
                verification: VerificationKind::MetadataAnalysis,
                coverage: None,
                payload,
                record: None,
            },
        )
        .unwrap();
        writer.push(&native, encoded).unwrap();
    }
    let pages = writer.finish(native).unwrap();
    let prepared = PreparedLineage { pages, snapshot };
    let receipt_id = receipt.id.clone();
    conn.with_immediate_tx(|tx| {
        StructureReceiptRepo::new(&tx)
            .insert_in_transaction(
                &StructureReceiptScope {
                    owner: owner.clone(),
                    source_revision: source.clone(),
                },
                &StoredStructureReceipt::Snapshot(receipt),
            )
            .unwrap();
        if let Some(checkpoint) = &output_checkpoint {
            StructureRunRepo::new(&tx)
                .save_checkpoint_in_transaction(&owner, &work_key, checkpoint)
                .unwrap();
        }
        let checkpoint = prepared.pages.identity.checkpoint(PROJECTION)?;
        StructureRunRepo::new(&tx)
            .save_checkpoint_in_transaction(
                &owner,
                &work_key,
                &persistence_sqlite::repositories::RunCheckpoint {
                    checkpoint_id: format!("lineage:{}", checkpoint.intent_id),
                    payload: serde_json::to_value(checkpoint)?,
                },
            )
            .unwrap();
        StructureRunRepo::new(&tx)
            .transition_activity_in_transaction(
                &owner,
                RunActivityUpdate {
                    work_key: &work_key,
                    expected: ActivityState::Running,
                    next: ActivityState::Succeeded,
                    receipt: Some(&receipt_id),
                    failure: None,
                },
            )
            .unwrap();
        let repo = EvidenceLineageRepo::new(&tx);
        repo.record_receipt_in_transaction(tx, &receipt_ref)
            .unwrap();
        let version = &prepared.pages.identity.version;
        repo.publish_in_transaction(
            tx,
            &AssertionPublication {
                version,
                relation: LineageRelationKind::Observation,
                head: HeadExpectation::Preserve,
                actor_id: "system",
                projections: &[ProjectionRequest {
                    projection: PROJECTION.into(),
                }],
            },
        )
        .unwrap();
        let manifest_fact = super::super::pages::PreparedFact {
            version: version.clone(),
            relation: LineageRelationKind::Observation,
            verification: VerificationKind::MetadataAnalysis,
            coverage: None,
            record: None,
        };
        let root_link = publication::execution_link(&binding, &manifest_fact).unwrap();
        repo.record_execution_in_transaction(tx, &root_link, "system")
            .unwrap();
        Ok::<_, LineagePublicationError>(())
    })
    .unwrap();

    let recovered = prepared.into_projection().unwrap();
    PipelineScenario {
        dir,
        conn,
        source,
        recovered,
        total_facts: fact_count,
    }
}

type DbSnapshot = persistence_sqlite::test_fixtures::CanonicalLineageSnapshot;

fn snapshot_db(conn: &CaseWriteSession) -> DbSnapshot {
    persistence_sqlite::test_fixtures::canonical_lineage_snapshot(conn).unwrap()
}

fn fact_count(conn: &CaseWriteSession) -> i64 {
    persistence_sqlite::test_fixtures::canonical_fact_count(conn).unwrap()
}

#[test]
fn pipeline_determinism_across_cpu_1_2_8_resource_occupancy_and_cross_page() {
    let configs: &[(&str, u64, u64, u64)] = &[
        ("cpu1", 1, 1, 0),
        ("cpu2", 2, 2, 0),
        ("cpu8", 8, 8, 0),
        (
            "tight-bytes",
            4,
            4,
            64 * 1024 * 1024 - 2 * 1024 * 1024 - 96 * 1024,
        ),
        ("tight-workers", 4, 1, 0),
    ];
    let mut reference = None;
    for &(label, cpu, workers, hold_bytes) in configs {
        let pool = test_pool(cpu, workers, 64 * 1024 * 1024);
        let _scope = pool.enter();
        let policy = default_policy(cpu as u32, 72, 1024 * 1024);
        let mut scenario = build_scenario("determinism", policy.clone(), 216, false);
        assert_eq!(scenario.recovered.pages.manifest.page_count, 3);
        let held = (hold_bytes > 0).then(|| {
            pool.try_acquire(
                Resources {
                    bytes: hold_bytes,
                    ..Default::default()
                },
                None,
            )
            .unwrap()
        });
        let cancel = AtomicBool::new(false);
        let report = drain(
            &mut scenario.conn,
            &mut scenario.recovered,
            "determinism-owner",
            &policy,
            &cancel,
            None,
        )
        .unwrap();
        assert!(report.complete, "{label}");
        assert_eq!(report.completed_pages, 3, "{label}");
        assert_eq!(report.fact_count, 216, "{label}");
        assert_eq!(fact_count(&scenario.conn), 216, "{label}");
        assert!(
            LedgerRepo::new(&scenario.conn)
                .verify(Some("case-a"))
                .unwrap()
                .valid,
            "{label}"
        );
        let actual = snapshot_db(&scenario.conn);
        if let Some(expected) = &reference {
            assert_eq!(&actual, expected, "mismatch for config {label}");
        } else {
            reference = Some(actual);
        }
        drop(held);
        drop(scenario.recovered);
        assert_eq!(
            pool.snapshot().0,
            Resources::default(),
            "leaked permits for {label}"
        );
    }
}

#[test]
fn prepare_stage_failure_keeps_cursor_and_releases_resources() {
    let root_pool = test_pool(4, 4, 64 * 1024 * 1024);
    let workspace = root_pool
        .bounded_scope(
            Resources {
                bytes: 3 * 1024 * 1024,
                metadata: 3 * 1024 * 1024,
                readers: 4,
                handles: 64,
                workers: 4,
                cpu: 4,
                catalogs: 16,
                io_domains: 4,
            },
            None,
        )
        .unwrap();
    let pool = workspace.pool();
    let _scope = pool.enter();
    let policy = default_policy(4, 48, 1024 * 1024);
    let mut scenario = build_scenario("prep-fail", policy.clone(), 48, false);
    // Hold remaining bytes inside child workspace so joint 2-group admission returns Busy.
    let held = pool
        .try_acquire(
            Resources {
                bytes: pool.available().bytes,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let before = pool.snapshot().0;
    let cancel = AtomicBool::new(false);
    let err = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "prep-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap_err();
    assert!(matches!(
        err,
        LineagePublicationError::Resource(ResourceError::Busy)
    ));
    let reader =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.dir.path().join("app.db"))
            .unwrap();
    assert_eq!(fact_count(&reader), 0);
    assert_eq!(scenario.recovered.completed_pages, 0);
    assert_eq!(pool.snapshot().0, before);
    drop(held);
    let report = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "prep-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap();
    assert!(report.complete);
    assert_eq!(fact_count(&reader), 48);
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn current_group_write_failure_rolls_back_page_keeps_cursor_and_rereads() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 48, 1024 * 1024);
    let mut scenario = build_scenario("group-write-fail", policy.clone(), 96, false);
    let before = pool.snapshot().0;
    // Fail on the 20th fact insert (inside group 1, after group 0 inserted 16 rows).
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &scenario.conn,
        persistence_sqlite::test_fixtures::RuntimeFault::SecondFactGroupWrite,
        true,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    assert!(drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "write-fail-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .is_err());
    let reader =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.dir.path().join("app.db"))
            .unwrap();
    assert_eq!(fact_count(&reader), 0);
    assert_eq!(scenario.recovered.completed_pages, 0);
    assert_eq!(pool.snapshot().0, before);
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &scenario.conn,
        persistence_sqlite::test_fixtures::RuntimeFault::SecondFactGroupWrite,
        false,
    )
    .unwrap();
    let report = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "write-fail-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap();
    assert!(report.complete);
    assert_eq!(fact_count(&reader), 96);
    assert!(
        LedgerRepo::new(&reader)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn next_group_prepare_failure_rolls_back_current_group_and_releases_resources() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    // 24 facts on 1 page: publication order is rev, so pos 0..16 (group 0) are valid,
    // while pos 16..24 (group 1) contains fact[0] > MAX_LINEAGE_RECORD_BYTES.
    let policy = default_policy(4, 24, 1024 * 1024);
    let mut scenario = build_scenario("next-group-fail", policy.clone(), 24, true);
    let before = pool.snapshot().0;
    let cancel = AtomicBool::new(false);
    let err = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "next-fail-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            LineagePublicationError::Repository(LineageRepoError::Limit("record bytes"))
        ),
        "unexpected error: {err:?}"
    );
    let reader =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.dir.path().join("app.db"))
            .unwrap();
    assert_eq!(fact_count(&reader), 0);
    assert_eq!(scenario.recovered.completed_pages, 0);
    assert_eq!(pool.snapshot().0, before);
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn commit_failure_rolls_back_page_preserves_cursor_and_recovers() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 48, 1024 * 1024);
    let mut scenario = build_scenario("commit-fail", policy.clone(), 96, false);
    let before = pool.snapshot().0;
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &scenario.conn,
        persistence_sqlite::test_fixtures::RuntimeFault::PageProgressCommit,
        true,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    assert!(drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "commit-fail-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .is_err());
    let reader =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.dir.path().join("app.db"))
            .unwrap();
    assert_eq!(fact_count(&reader), 0);
    assert_eq!(scenario.recovered.completed_pages, 0);
    assert_eq!(pool.snapshot().0, before);
    persistence_sqlite::test_fixtures::set_runtime_fault(
        &scenario.conn,
        persistence_sqlite::test_fixtures::RuntimeFault::PageProgressCommit,
        false,
    )
    .unwrap();
    let report = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "commit-fail-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap();
    assert!(report.complete);
    assert_eq!(fact_count(&reader), 96);
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn cancellation_mid_page_rolls_back_and_releases_all_resources() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 48, 1024 * 1024);
    let mut scenario = build_scenario("cancel-mid", policy.clone(), 96, false);
    let before = pool.snapshot().0;
    let cancel = Arc::new(AtomicBool::new(false));
    let cancel_hook = Arc::clone(&cancel);
    let inserts = Arc::new(AtomicUsize::new(0));
    let inserts_hook = Arc::clone(&inserts);
    persistence_sqlite::test_fixtures::observe_assertion_inserts(&mut scenario.conn, move || {
        if inserts_hook.fetch_add(1, Ordering::Relaxed) + 1 == 16 {
            cancel_hook.store(true, Ordering::Release);
        }
    })
    .unwrap();
    assert!(drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "cancel-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .is_err());
    let reader =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.dir.path().join("app.db"))
            .unwrap();
    assert_eq!(fact_count(&reader), 0);
    assert_eq!(scenario.recovered.completed_pages, 0);
    assert_eq!(pool.snapshot().0, before);
    persistence_sqlite::test_fixtures::clear_assertion_insert_observer(&mut scenario.conn).unwrap();
    cancel.store(false, Ordering::Release);
    let report = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "cancel-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap();
    assert!(report.complete);
    assert_eq!(fact_count(&reader), 96);
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn source_revocation_rejects_second_page_and_preserves_committed_first_page() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 48, 1024 * 1024);
    let mut scenario = build_scenario("source-revoke", policy.clone(), 96, false);
    let cancel = AtomicBool::new(false);
    let first = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "revoke-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .unwrap();
    assert_eq!(first.completed_pages, 1);
    assert!(!first.complete);
    SourceRevisionRepo::new(&scenario.conn)
        .bind(
            "case-a",
            &scenario.source.source_id,
            &rev_content(
                b"replaced source bytes after page 0",
                Some("replaced-meta".into()),
            ),
            true,
        )
        .unwrap();
    let err = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "revoke-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap_err();
    assert!(
        matches!(
            err,
            LineagePublicationError::AnalysisStorage(
                AnalysisResultError::SourceChanged | AnalysisResultError::Database(_)
            ) | LineagePublicationError::Repository(LineageRepoError::StaleRevision)
        ),
        "unexpected error: {err:?}"
    );
    let reader =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.dir.path().join("app.db"))
            .unwrap();
    assert_eq!(fact_count(&reader), 48);
    assert_eq!(scenario.recovered.completed_pages, 1);
    assert!(
        LedgerRepo::new(&reader)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

#[test]
fn write_transaction_acquires_zero_new_page_bytes_across_groups() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 48, 1024 * 1024);
    let mut scenario = build_scenario("no-tx-alloc", policy.clone(), 96, false);
    let observed_bytes = Arc::new(AtomicUsize::new(0));
    let observed_max = Arc::new(AtomicUsize::new(0));
    let bytes_ref = Arc::clone(&observed_bytes);
    let max_ref = Arc::clone(&observed_max);
    let pool_hook = pool.clone();
    persistence_sqlite::test_fixtures::observe_assertion_inserts(&mut scenario.conn, move || {
        let current = pool_hook.snapshot().0.bytes as usize;
        let prev = bytes_ref.swap(current, Ordering::Relaxed);
        max_ref.fetch_max(current, Ordering::Relaxed);
        if prev != 0 {
            assert!(
                current <= prev,
                "page bytes grew during write transaction: {prev} -> {current}"
            );
        }
    })
    .unwrap();
    let cancel = AtomicBool::new(false);
    let report = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "no-alloc-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .unwrap();
    assert_eq!(report.completed_pages, 1);
    assert!(observed_max.load(Ordering::Relaxed) <= 5 * 1024 * 1024);
    // Reset per-page tracker before page 2 and drain remainder.
    observed_bytes.store(0, Ordering::Relaxed);
    let report = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "no-alloc-owner",
        &policy,
        &cancel,
        None,
    )
    .unwrap();
    assert!(report.complete);
    assert_eq!(scenario.total_facts, 96);
    assert_eq!(fact_count(&scenario.conn), 96);
    drop(scenario.recovered);
    assert_eq!(pool.snapshot().0, Resources::default());
}

fn test_two_page_batch(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    owner: &str,
    policy: &StructureResourcePolicy,
    cancel: &AtomicBool,
) -> Result<u32, LineagePublicationError> {
    use super::super::projection::{drain_canonical_batch, ProjectionLease};
    let checkpoint = recovered.pages.identity.checkpoint(PROJECTION)?;
    let mut session = persistence_sqlite::repositories::ProjectionSession::new(
        connection,
        &checkpoint.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )?;
    let next = recovered.next.clone().expect("test has pending pages");
    // Keep the two-page atomicity test independent of machine load.
    drain_canonical_batch(
        connection,
        recovered,
        next,
        &ProjectionLease {
            checkpoint: &checkpoint,
            owner,
            duration_ms: session.lease_duration_ms.get(),
        },
        policy,
        cancel,
        &mut session,
        2,
        std::time::Duration::from_secs(120),
    )
    .map(|(count, _)| count)
}

fn await_scheduler_turn(
    mut step: impl FnMut() -> super::super::LineagePublicationResult<
        super::super::projection::LineageDrainReport,
    >,
) -> super::super::projection::LineageDrainReport {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
    loop {
        match step() {
            Err(
                super::super::LineagePublicationError::Resource(
                    source_kernel::resources::ResourceError::Busy,
                )
                | super::super::LineagePublicationError::PrefetchPending,
            ) if std::time::Instant::now() < deadline => {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            result => return result.expect("scheduler turn did not settle"),
        }
    }
}

#[test]
fn scheduler_turn_commits_two_pages_then_yields_before_the_third() {
    use super::super::projection::{drain_with_window, DrainWindow};
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 2, 1024 * 1024);
    let mut scenario = build_scenario("scheduler-turn", policy.clone(), 6, false);
    let checkpoint = scenario
        .recovered
        .pages
        .identity
        .checkpoint(PROJECTION)
        .unwrap();
    let mut session = persistence_sqlite::repositories::ProjectionSession::new(
        &scenario.conn,
        &checkpoint.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    // Make the page-count assertion deterministic, independently of disk load.
    let first = await_scheduler_turn(|| {
        drain_with_window(
            &mut scenario.conn,
            &mut scenario.recovered,
            "scheduler-owner",
            &policy,
            &cancel,
            DrainWindow::SchedulerTurn(std::time::Duration::from_secs(120), false),
            &mut session,
        )
    });
    assert_eq!(first.completed_pages, 2);
    assert!(!first.complete);
    assert_eq!(fact_count(&scenario.conn), 4);
    let second = await_scheduler_turn(|| {
        scenario.recovered.drain_scheduler_turn(
            &mut scenario.conn,
            "scheduler-owner",
            &policy,
            &cancel,
            &mut session,
            false,
        )
    });
    assert_eq!(second.completed_pages, 3);
    assert!(second.complete);
    assert_eq!(fact_count(&scenario.conn), 6);
}

#[test]
fn archive_build_can_advance_but_registration_waits_for_namespace_writers() {
    use super::super::projection::archive_turn_limit;

    assert_eq!(archive_turn_limit(228, false, true), 16);
    assert_eq!(archive_turn_limit(16, false, true), 16);
    assert_eq!(archive_turn_limit(2, false, true), 2);
    assert_eq!(archive_turn_limit(1, false, true), 1);
    assert_eq!(archive_turn_limit(1, true, true), 0);
    assert_eq!(archive_turn_limit(1, true, false), 1);
}

#[test]
fn scheduler_turn_resumes_expired_projection_from_committed_page() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 2, 1024 * 1024);
    let mut scenario = build_scenario("expired-scheduler-turn", policy.clone(), 6, false);
    let cancel = Arc::new(AtomicBool::new(false));
    let first = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "scheduler-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .unwrap();
    assert_eq!(first.completed_pages, 1);
    assert_eq!(fact_count(&scenario.conn), 2);
    let old_claim = scenario.recovered.claim.clone().unwrap();
    let checkpoint = &first.checkpoint;
    assert_eq!(
        persistence_sqlite::test_fixtures::set_projection_lease(
            &scenario.conn,
            &checkpoint.case_id,
            &checkpoint.intent_id,
            1,
        )
        .unwrap(),
        1
    );
    let cancelled = Arc::new(AtomicBool::new(false));
    let injected = Arc::clone(&cancelled);
    let cancel_on_write = Arc::clone(&cancel);
    persistence_sqlite::test_fixtures::observe_assertion_inserts(&mut scenario.conn, move || {
        if !injected.swap(true, Ordering::AcqRel) {
            cancel_on_write.store(true, Ordering::Release);
        }
    })
    .unwrap();
    assert!(test_two_page_batch(
        &mut scenario.conn,
        &mut scenario.recovered,
        "scheduler-owner",
        &policy,
        &cancel,
    )
    .is_err());
    assert_eq!(scenario.recovered.claim.as_ref(), Some(&old_claim));
    assert_eq!(scenario.recovered.completed_pages, 1);
    assert_eq!(fact_count(&scenario.conn), 2);
    let rolled_back = EvidenceLineageRepo::new(&scenario.conn)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(rolled_back.claim.as_ref(), Some(&old_claim));
    assert_eq!(rolled_back.lease_until_ms, Some(1));
    assert_eq!(rolled_back.progress.completed_items, 1);
    cancel.store(false, Ordering::Release);
    let mut session = persistence_sqlite::repositories::ProjectionSession::new(
        &scenario.conn,
        &checkpoint.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )
    .unwrap();
    let mut step = || {
        await_scheduler_turn(|| {
            scenario.recovered.drain_scheduler_turn(
                &mut scenario.conn,
                "scheduler-owner",
                &policy,
                &cancel,
                &mut session,
                false,
            )
        })
    };
    let resumed = step();
    assert!(resumed.completed_pages > first.completed_pages);
    assert!(resumed.complete || step().complete);
    assert!(
        cancelled.load(Ordering::Acquire),
        "fixture never reached a write"
    );
    let intent = EvidenceLineageRepo::new(&scenario.conn)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(
        intent.claim.unwrap().attempt_number,
        old_claim.attempt_number + 1
    );
    assert_eq!(intent.progress.completed_items, 3);
    assert_eq!(fact_count(&scenario.conn), 6);
    assert!(
        LedgerRepo::new(&scenario.conn)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn expired_cached_claim_cannot_take_over_a_newer_attempt() {
    use persistence_sqlite::repositories::LineageRepoError;
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 2, 1024 * 1024);
    let mut scenario = build_scenario("replaced-scheduler-owner", policy.clone(), 6, false);
    let cancel = AtomicBool::new(false);
    let first = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        "scheduler-owner",
        &policy,
        &cancel,
        Some(1),
    )
    .unwrap();
    let checkpoint = &first.checkpoint;
    let run = &scenario.recovered.binding().owner.key;
    let replacement = scenario
        .conn
        .with_immediate_tx(|tx| {
            let repo = EvidenceLineageRepo::new(tx);
            persistence_sqlite::test_fixtures::set_projection_lease(
                tx,
                &checkpoint.case_id,
                &checkpoint.intent_id,
                1,
            )?;
            assert!(repo.recover_expired_projection_for_run_in_transaction(
                tx,
                run,
                &checkpoint.intent_id,
                PROJECTION,
                2,
            )?);
            // Even the same worker ID cannot reuse the old attempt number.
            repo.claim_projection_in_transaction(
                tx,
                &checkpoint.case_id,
                &checkpoint.intent_id,
                "scheduler-owner",
                2,
                1,
            )
        })
        .unwrap();
    let before = snapshot_db(&scenario.conn);
    assert!(matches!(
        drain(
            &mut scenario.conn,
            &mut scenario.recovered,
            "scheduler-owner",
            &policy,
            &cancel,
            Some(1),
        ),
        Err(LineagePublicationError::Repository(
            LineageRepoError::LostProjectionOwner
        ))
    ));
    let intent = EvidenceLineageRepo::new(&scenario.conn)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(intent.claim, Some(replacement));
    assert_eq!(intent.progress.completed_items, 1);
    assert_eq!(scenario.recovered.completed_pages, 1);
    assert_eq!(snapshot_db(&scenario.conn), before);
}

#[test]
fn scheduler_turn_reuses_the_previous_batch_target_and_bounds_it() {
    use super::super::projection::{drain_with_window, DrainWindow};
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 2, 1024 * 1024);
    let mut scenario = build_scenario("adaptive-scheduler-turn", policy.clone(), 46, false);
    let checkpoint = scenario
        .recovered
        .pages
        .identity
        .checkpoint(PROJECTION)
        .unwrap();
    let mut session = persistence_sqlite::repositories::ProjectionSession::new(
        &scenario.conn,
        &checkpoint.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )
    .unwrap();
    let cancel = AtomicBool::new(false);
    let mut step = |window| {
        await_scheduler_turn(|| {
            drain_with_window(
                &mut scenario.conn,
                &mut scenario.recovered,
                "scheduler-owner",
                &policy,
                &cancel,
                DrainWindow::SchedulerTurn(window, false),
                &mut session,
            )
        })
    };
    let ample = std::time::Duration::from_secs(120);
    assert_eq!(step(ample).completed_pages, 2);
    // Unlike a local variable reset to two, the next turn can grow to the cap.
    assert_eq!(step(ample).completed_pages, 18);
    // Overrunning the time budget reduces the next turn to one full page.
    assert_eq!(step(std::time::Duration::from_nanos(1)).completed_pages, 19);
    assert_eq!(step(ample).completed_pages, 20);
    let last = step(ample);
    assert_eq!(last.completed_pages, 23);
    assert!(last.complete);
    assert_eq!(fact_count(&scenario.conn), 46);
}

#[test]
fn cancelled_second_page_rolls_back_batch_and_reopens_at_prior_checkpoint() {
    let pool = test_pool(4, 4, 64 * 1024 * 1024);
    let _scope = pool.enter();
    let policy = default_policy(4, 2, 1024 * 1024);
    let mut scenario =
        build_scenario_with_snapshot("cancel-second-page", policy.clone(), 6, false, true);
    let cancel = Arc::new(AtomicBool::new(false));
    let owner = "multi-page-owner";
    let initial = drain(
        &mut scenario.conn,
        &mut scenario.recovered,
        owner,
        &policy,
        &cancel,
        Some(1),
    )
    .unwrap();
    assert_eq!(initial.completed_pages, 1);
    let expected_cursor = scenario.recovered.next.clone();
    let before = snapshot_db(&scenario.conn);

    let (start_read, read_trigger) = std::sync::mpsc::sync_channel(1);
    let (read_done, wait_for_read) = std::sync::mpsc::sync_channel(1);
    let (reader_opened, wait_for_reader) = std::sync::mpsc::sync_channel(1);
    let db_path = scenario.dir.path().join("app.db");
    let timeout = std::time::Duration::from_secs(10);
    let reader = std::thread::spawn(move || {
        let connection = persistence_sqlite::CaseReadSession::open(&db_path).unwrap();
        reader_opened.send(()).unwrap();
        read_trigger.recv_timeout(timeout).unwrap();
        let visible = persistence_sqlite::test_fixtures::canonical_fact_count(&connection);
        let _ = read_done.send(());
        visible
    });
    wait_for_reader.recv_timeout(timeout).unwrap();

    let inserts = Arc::new(AtomicUsize::new(0));
    let read_while_writing = Arc::new(AtomicBool::new(false));
    let hook_read = Arc::clone(&read_while_writing);
    let hook_inserts = Arc::clone(&inserts);
    let hook_cancel = Arc::clone(&cancel);
    persistence_sqlite::test_fixtures::observe_assertion_inserts(&mut scenario.conn, move || {
        if hook_inserts.fetch_add(1, Ordering::Relaxed) + 1 == 3 {
            // The reader sees only the prior checkpoint while page two is being written.
            let _ = start_read.try_send(());
            hook_read.store(
                wait_for_read.recv_timeout(timeout).is_ok(),
                Ordering::Release,
            );
            hook_cancel.store(true, Ordering::Release);
        }
    })
    .unwrap();
    assert!(test_two_page_batch(
        &mut scenario.conn,
        &mut scenario.recovered,
        owner,
        &policy,
        &cancel,
    )
    .is_err());
    assert!(
        inserts.load(Ordering::Relaxed) >= 3,
        "second page was not reached"
    );
    assert_eq!(reader.join().unwrap().unwrap(), 2);
    assert!(read_while_writing.load(Ordering::Acquire));
    assert_eq!(scenario.recovered.completed_pages, 1);
    assert_eq!(scenario.recovered.next, expected_cursor);
    let first = super::super::page_storage::read_page(
        scenario.recovered.pages.native.store().unwrap(),
        &scenario.recovered.pages.manifest,
        &scenario.recovered.pages.binding_blake3,
        expected_cursor.as_ref().unwrap(),
        &AtomicBool::new(false),
    )
    .unwrap();
    let snapshot = scenario.recovered.snapshot.as_mut().unwrap();
    let mut prepared = snapshot.prepare_page(&first).unwrap();
    assert!(snapshot.resume_page(&mut prepared).is_ok());
    let claim = scenario.recovered.claim.take();
    drop(scenario.recovered);
    drop(scenario.conn);

    let mut conn = CaseWriteSession::open_existing(&scenario.dir.path().join("app.db")).unwrap();
    assert_eq!(snapshot_db(&conn), before);
    cancel.store(false, Ordering::Release);
    let mut reopened = super::super::recovery::recover(
        &conn,
        scenario.dir.path(),
        &initial.checkpoint,
        &policy,
        &cancel,
    )
    .unwrap();
    assert_eq!(reopened.completed_pages, 1);
    assert_eq!(reopened.next, expected_cursor);
    // This is the same worker resuming with its still-live lease.
    reopened.claim = claim;
    assert_eq!(
        test_two_page_batch(&mut conn, &mut reopened, owner, &policy, &cancel,).unwrap(),
        2
    );
    assert_eq!(reopened.completed_pages, 3);
    assert!(reopened.next.is_none());
    assert_eq!(fact_count(&conn), 6);
    assert!(LedgerRepo::new(&conn).verify(Some("case-a")).unwrap().valid);
}

#[test]
fn compute_lanes_runner_matches_between_single_and_multi_cpu_and_honors_cancel() {
    use persistence_sqlite::repositories::ArchiveWorkRunner;
    use std::sync::OnceLock;

    let count = 129usize;
    let cancel = AtomicBool::new(false);
    let run_with_pool = |cpu: u64| -> Vec<usize> {
        let pool = test_pool(cpu, cpu, 16 * 1024 * 1024);
        let _guard = pool.enter();
        let lanes = super::super::record_batch::ComputeLanes::acquire(count, 0, &cancel).unwrap();
        let runner = super::super::record_batch::ComputeLanesRunner(&lanes);
        let slots: Vec<OnceLock<usize>> = (0..count).map(|_| OnceLock::new()).collect();
        runner.run_indexed(count, &cancel, &|idx| {
            let _ = slots[idx].set(idx.wrapping_mul(31).wrapping_add(7));
        });
        slots.into_iter().map(|s| s.into_inner().unwrap()).collect()
    };
    let single = run_with_pool(1);
    let multi = run_with_pool(4);
    assert_eq!(multi, single);

    let stop = AtomicBool::new(true);
    let pool = test_pool(4, 4, 16 * 1024 * 1024);
    let _guard = pool.enter();
    let lanes =
        super::super::record_batch::ComputeLanes::acquire(count, 0, &AtomicBool::new(false))
            .unwrap();
    let runner = super::super::record_batch::ComputeLanesRunner(&lanes);
    let calls = AtomicUsize::new(0);
    runner.run_indexed(count, &stop, &|_| {
        calls.fetch_add(1, Ordering::Relaxed);
    });
    assert_eq!(calls.load(Ordering::Relaxed), 0);

    // YieldThrottle checks cancel on every item, and deadline/yield every 32 rows or 256 KiB.
    let mut throttle = super::super::record_batch::YieldThrottle::new();
    let past = std::time::Instant::now()
        .checked_sub(std::time::Duration::from_secs(1))
        .unwrap();
    for _ in 0..31 {
        assert!(!throttle
            .tick(1, &AtomicBool::new(false), None, Some(past))
            .unwrap());
    }
    assert!(throttle
        .tick(1, &AtomicBool::new(false), None, Some(past))
        .unwrap());
    assert!(!throttle
        .tick(128 * 1024, &AtomicBool::new(false), None, Some(past))
        .unwrap());
    assert!(throttle
        .tick(128 * 1024, &AtomicBool::new(false), None, Some(past))
        .unwrap());
    assert!(throttle
        .tick(1, &AtomicBool::new(true), None, None)
        .is_err());
    assert!(throttle
        .tick(256 * 1024, &AtomicBool::new(false), Some(0), None)
        .is_err());
}
