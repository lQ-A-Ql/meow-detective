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
        canonical_identity_digest, AcquisitionId, ActivityState, ActivitySubject,
        OrderingRequirement, ReadPriority, RunKey, RunOwner, RunRequestEnvelope, RunState,
        SnapshotAnalysisReceipt, SourceCaptureRef, SourceRevisionContent, SourceRevisionRef,
        StructureAttemptRef, StructureResourcePolicy, WorkIdentity,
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
    let dir = tempfile::tempdir().unwrap();
    let mut conn =
        persistence_sqlite::CaseWriteSession::open_or_create(&dir.path().join("app.db")).unwrap();
    conn.run_migrations().unwrap();
    persistence_sqlite::test_fixtures::insert_case(&conn, "case-a", "Pipeline").unwrap();
    let raw_path = dir.path().join("source-a.raw");
    let raw_bytes = b"actual immutable evidence bytes for pipeline";
    std::fs::write(&raw_path, raw_bytes).unwrap();
    let case_id = CaseId("case-a".into());
    let data_source = DataSource {
        id: DataSourceId("source-a".into()),
        name: "source-a".into(),
        kind: DataSourceKind::Raw,
        source_path: raw_path.clone(),
        imported_at: Utc::now(),
        provenance: DataSourceProvenance::unknown(),
    };
    let mut storage = persistence_source::control::source_storage("source-a", None, None);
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
            "source-a",
            &rev_content(raw_bytes, Some(captured.metadata_identity())),
            false,
        )
        .unwrap();
    let source = revisions.current("case-a", "source-a").unwrap().0;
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
        selector_sha256: subject.selector_digest().unwrap(),
        version_witness_sha256: canonical_identity_digest("metadata-version", &source).unwrap(),
        scope_witness_sha256: canonical_identity_digest("metadata-scope", &source).unwrap(),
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
    let definition_sha256 =
        canonical_identity_digest("structure-activity-definition-v1", &definition).unwrap();
    let activity = RunActivityRegistration {
        activity: ActivityRecord {
            case_id: "case-a".into(),
            run_id: owner.activity_run_id().unwrap(),
            work_key: work_key.clone(),
            attempt_id: owner.attempt_id.clone(),
            owner_id: owner.owner_id.clone(),
            definition_sha256: definition_sha256.clone(),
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
        canonical_identity_digest("source-read-scope-v1", &dependencies).unwrap(),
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
    let receipt_ref = ReceiptRef::from_snapshot(&receipt).unwrap();
    let binding = LineageBinding {
        owner: owner.clone(),
        work_key: work_key.clone(),
        definition_sha256,
        receipt: receipt_ref.clone(),
        parser_id: "source-revision-metadata".into(),
        parser_version: "1".into(),
        policy_version: receipt.policy_version.clone(),
    };
    let origin = LineageOrigin::Snapshot {
        reference,
        scope: AnalysisResultScope::VerifiedPhysical,
        native_kind: None,
        analysis_profile: None,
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
    let prepared = PreparedLineage {
        pages,
        snapshot: None,
    };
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
            pool.acquire(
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
        .acquire(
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
