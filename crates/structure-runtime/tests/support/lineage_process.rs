#[path = "../../../fs-lvm/tests/support/synthetic_pv.rs"]
mod synthetic_pv;
use crate as structure_runtime;
use domain::structure::{canonical_identity, ActivityState, RunOwner, StructureRequest};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::ProjectionState;
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::RunCheckpoint;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureReceiptScope;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess as _;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    process::Command,
    sync::{atomic::AtomicBool, Arc},
};
use structure_runtime::{
    evidence_lineage::{self, LineageCheckpoint},
    structure_runtime::{
        frontier::CapabilityIndex,
        native_discovery::{native_source_seed, register_native_discovery},
        run_resources::RunResources,
        target_control::ActivityConsumers,
        ActivityDefinition, ActivityProof, BindingContext, BindingDecision, ExecutableRegistry,
        ExecutionContext, NativeActivityResult,
    },
};

#[derive(Serialize, Deserialize)]
struct Scenario {
    root: PathBuf,
    request: StructureRequest,
    owner: RunOwner,
    activity: ActivityDefinition,
    lease_ms: std::num::NonZeroU32,
}

fn launch(root: &Path, path: &Path, phase: &str) -> std::process::ExitStatus {
    let source_ownership = persistence_source::runtime::close_case_source_stores(root)
        .unwrap()
        .expect("the parent must release every source before the child starts");
    let status = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "tests::structure_lineage_process_recovery::lineage_process_worker",
            "--ignored",
            "--nocapture",
        ])
        .env("FORENSICS_LINEAGE_SCENARIO", path)
        .env("FORENSICS_LINEAGE_PHASE", phase)
        .status()
        .unwrap();
    drop(source_ownership);
    status
}

pub fn accept(phase: &str) {
    let mut case = super::catalog_fixture::Fixture::new();
    let captures = super::discovery::images(&mut case, "lvm-native/shared-ext4", "pv", 1);
    accept_inputs(
        phase,
        case,
        captures,
        persistence_sqlite::repositories::ProjectionSession::DEFAULT_LEASE_MS,
    );
}

pub fn generated_projection_exit() {
    let mut case = super::catalog_fixture::Fixture::new();
    let path = case.root.path().join("input-0.raw");
    let uuid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let metadata = format!(
        r#"test_vg {{
id="vg-recovery"
seqno=1
extent_size=2
physical_volumes {{ pv0 {{ id="{uuid}" pe_start=5 pe_count=128 }} }}
logical_volumes {{ root {{ id="lv-recovery" segment_count=1
segment1 {{ start_extent=0 extent_count=64 type="striped" stripe_count=1 stripes=["pv0",0] }} }} }}
}}
"#
    );
    let pv = synthetic_pv::build_synthetic_lvm_pv_with_metadata(uuid, &metadata);
    std::fs::write(&path, pv).unwrap();
    let capture = super::discovery::freeze(
        &mut case,
        &path,
        domain::structure::StructureBootstrapSourceKind::RawFile,
    );
    accept_inputs(
        "during_projection",
        case,
        vec![capture],
        std::num::NonZeroU32::new(2_000).unwrap(),
    );
}

fn accept_inputs(
    phase: &str,
    case: super::catalog_fixture::Fixture,
    captures: Vec<domain::structure::SourceCaptureRef>,
    lease_ms: std::num::NonZeroU32,
) {
    let mut request = case.request(captures.clone());
    request.resource_policy.page_rows = 1;
    if phase == "first_page_busy" {
        request.resource_policy.cpu = 1;
    }
    let owner = case.running(&request, "lineage-crash");
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let seed = native_source_seed(
        &case.connection,
        &captures[0],
        &structure_runtime::structure_runtime::source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let admitted = BTreeMap::from([(
        canonical_identity("source-capture-v1", &captures[0]).unwrap(),
        captures[0].clone(),
    )]);
    let capabilities = CapabilityIndex::new(8).unwrap();
    let BindingDecision::Bound(mut definitions) = registry
        .get("native-probe-physical", "probe-native-source")
        .unwrap()
        .bind(&BindingContext {
            request: &request,
            changed: &seed,
            capabilities: &capabilities,
            admitted_captures: &admitted,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("actual native probe");
    };
    let activity = definitions.remove(0);
    case.admit(&owner, &activity);
    let scenario = Scenario {
        root: case.root.path().into(),
        request,
        owner,
        activity,
        lease_ms,
    };
    let path = case.root.path().join("lineage-process.json");
    std::fs::write(&path, serde_json::to_vec(&scenario).unwrap()).unwrap();
    assert_eq!(
        launch(
            case.root.path(),
            &path,
            if phase == "replaced_source" {
                "after_case_commit"
            } else {
                phase
            }
        )
        .code(),
        Some(73)
    );
    let runs = StructureRunRepo::new(&case.connection);
    let work = scenario.activity.key().unwrap();
    let activity = runs
        .get_activity(&scenario.owner.key, &scenario.owner.attempt_id, &work)
        .unwrap()
        .unwrap();
    let committed = [
        "after_case_commit",
        "during_projection",
        "replaced_source",
        "page_failure",
        "first_page_busy",
    ]
    .contains(&phase);
    assert_eq!(
        activity.registration.activity.state,
        if committed {
            ActivityState::Succeeded
        } else {
            ActivityState::Running
        }
    );
    if !committed {
        let count: u64 =
            persistence_sqlite::test_fixtures::assertion_version_count(&case.connection).unwrap();
        assert_eq!(count, 0);
    }
    if phase == "after_case_commit" {
        assert_pending_resumption(&case.connection, &scenario, true);
    }
    if committed {
        let original = case.root.path().join("input-0.raw");
        std::fs::rename(&original, original.with_extension("unavailable")).unwrap();
    }
    if phase == "replaced_source" {
        let source = &scenario.request.source_scope[0].source;
        let repo = persistence_sqlite::repositories::SourceRevisionRepo::new(&case.connection);
        let (_, mut content) = repo.current(&source.case_id, &source.source_id).unwrap();
        content.metadata_identity = Some("registered-source-metadata-replacement".into());
        repo.bind(&source.case_id, &source.source_id, &content, true)
            .unwrap();
        let before = facts(&case.connection);
        assert!(launch(case.root.path(), &path, "recover").success());
        assert_eq!(facts(&case.connection), before);
        let failure: String =
            persistence_sqlite::test_fixtures::failed_projection_code(&case.connection)
                .map(|code| code.unwrap())
                .unwrap();
        assert_eq!(failure, "source_unavailable");
        return;
    }
    if phase == "during_projection" {
        wait_for_lease(&case.connection);
    }
    assert!(launch(case.root.path(), &path, "recover").success());
    let facts_before = facts(&case.connection);
    assert!(facts_before.len() > 1);
    assert!(launch(case.root.path(), &path, "recover").success());
    assert_eq!(facts(&case.connection), facts_before);
    let saved: LineageCheckpoint = serde_json::from_slice(
        &std::fs::read(case.root.path().join("lineage-checkpoint.json")).unwrap(),
    )
    .unwrap();
    let intent = EvidenceLineageRepo::new(&case.connection)
        .projection_intent(&case.case_id.0, &saved.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(intent.state, ProjectionState::Completed);
    assert!(intent.progress.cursor.is_none());
    let stored = runs
        .get_activity(&scenario.owner.key, &scenario.owner.attempt_id, &work)
        .unwrap()
        .unwrap();
    if committed {
        assert_eq!(
            stored.registration.activity.output_receipt,
            activity.registration.activity.output_receipt
        );
        assert!(!runs
            .activity_lineage_pending(&scenario.owner, &work)
            .unwrap());
        if phase == "after_case_commit" {
            assert_pending_resumption(&case.connection, &scenario, false);
        }
    }
}

fn assert_pending_resumption(
    connection: &persistence_sqlite::CaseWriteSession,
    scenario: &Scenario,
    pending: bool,
) {
    let runs = StructureRunRepo::new(connection);
    let key = scenario.activity.key().unwrap();
    let target = scenario.activity.subject.identity().unwrap();
    assert_eq!(
        runs.activity_lineage_pending(&scenario.owner, &key)
            .unwrap(),
        pending
    );
    assert_eq!(
        runs.target_lineage_pending(&scenario.owner, &target)
            .unwrap(),
        pending
    );
    let counts = facts(connection);
    let controls = persistence_sqlite::repositories::StructureRunControlRepo::new(connection);
    runs.transition(
        &scenario.owner,
        domain::structure::RunState::Running,
        domain::structure::RunState::Interrupted,
    )
    .unwrap();
    assert_concurrent_resume(
        connection,
        &scenario.owner,
        if pending {
            "resume-pending"
        } else {
            "resume-confirmation"
        },
    );
    let restored = runs.get(&scenario.owner.key).unwrap().unwrap();
    assert_eq!(restored.registration.owner, scenario.owner);
    assert_eq!(restored.attempt_number, 1);
    assert_eq!(restored.state, domain::structure::RunState::Queued);
    assert_eq!(
        controls
            .resumed_request(
                &scenario.owner.key,
                if pending {
                    "resume-pending"
                } else {
                    "resume-confirmation"
                }
            )
            .unwrap(),
        Some(scenario.owner.clone())
    );
    assert_eq!(facts(connection), counts);
    runs.transition(
        &scenario.owner,
        domain::structure::RunState::Queued,
        domain::structure::RunState::Running,
    )
    .unwrap();
}

fn assert_concurrent_resume(
    connection: &persistence_sqlite::CaseWriteSession,
    owner: &RunOwner,
    request: &str,
) {
    let database = connection.database_path().unwrap();
    let barrier = std::sync::Barrier::new(2);
    std::thread::scope(|scope| {
        let workers = (0..2)
            .map(|_| {
                scope.spawn(|| {
                    let connection =
                        persistence_sqlite::CaseWriteSession::open_existing(&database).unwrap();
                    barrier.wait();
                    persistence_sqlite::repositories::StructureRunControlRepo::new(&connection)
                        .resume_completed(owner, request)
                        .unwrap()
                })
            })
            .collect::<Vec<_>>();
        for worker in workers {
            assert!(worker.join().unwrap());
        }
    });
}

fn facts(connection: &persistence_sqlite::CaseWriteSession) -> Vec<(String, String)> {
    persistence_sqlite::test_fixtures::assertion_versions(connection).unwrap()
}

fn assert_first_page_busy(
    connection: &mut persistence_sqlite::CaseWriteSession,
    scenario: &Scenario,
    checkpoint: &LineageCheckpoint,
    recovered: &mut evidence_lineage::RecoveredLineage,
    cancel: &AtomicBool,
) {
    use source_kernel::resources::{current_pool, ResourceError, Resources};

    let held = current_pool()
        .try_acquire(
            Resources {
                cpu: 1,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    let result = evidence_lineage::drain(
        connection,
        recovered,
        &scenario.owner.owner_id,
        &scenario.request.resource_policy,
        cancel,
        Some(1),
    );
    assert!(
        matches!(
            result,
            Err(evidence_lineage::LineagePublicationError::Resource(
                ResourceError::Busy
            ))
        ),
        "{result:?}"
    );
    let intent = EvidenceLineageRepo::new(connection)
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(intent.progress.completed_items, 0);
    assert_eq!(intent.state, ProjectionState::Pending);
    assert!(intent.claim.is_none());
    drop(held);
}

fn wait_for_lease(connection: &persistence_sqlite::CaseWriteSession) {
    let (lease, pages): (u64, u64) =
        persistence_sqlite::test_fixtures::running_projection_lease(connection).unwrap();
    assert!(pages > 0);
    loop {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis() as u64;
        if now >= lease {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis((lease - now).min(30_000)));
    }
}

pub fn worker() {
    let path = PathBuf::from(std::env::var_os("FORENSICS_LINEAGE_SCENARIO").unwrap());
    let scenario: Scenario = serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
    let phase = std::env::var("FORENSICS_LINEAGE_PHASE").unwrap();
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&scenario.root.join("app.db")).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    if phase == "recover" {
        let checkpoint_path = scenario.root.join("lineage-checkpoint.json");
        let runs = StructureRunRepo::new(&connection);
        let saved = runs
            .get_activity(
                &scenario.owner.key,
                &scenario.owner.attempt_id,
                &scenario.activity.key().unwrap(),
            )
            .unwrap()
            .unwrap();
        if saved.registration.activity.state == ActivityState::Succeeded {
            let pool = source_kernel::resources::current_pool();
            let before = pool.snapshot().0;
            evidence_lineage::recover_pending_for_run(
                &mut connection,
                &scenario.root,
                &scenario.owner,
                &scenario.request.resource_policy,
                &cancel,
            )
            .unwrap();
            let after = pool.snapshot().0;
            assert_eq!(after.cpu, before.cpu);
            assert_eq!(after.workers, before.workers);
            return;
        }
        assert!(checkpoint_path.exists() || saved.registration.activity.output_receipt.is_none());
    }
    execute(&mut connection, &scenario, &phase, &cancel);
}

fn execute(
    connection: &mut persistence_sqlite::CaseWriteSession,
    scenario: &Scenario,
    phase: &str,
    cancel: &Arc<AtomicBool>,
) {
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_native_discovery(&mut registry).unwrap();
    let resources = RunResources::new(&scenario.request.resource_policy).unwrap();
    let _scope = resources.enter();
    let batch = source_kernel::source_runtime::VerificationBatch::new(Some(
        domain::structure::StructureAttemptRef {
            attempt_id: scenario.owner.attempt_id.clone(),
            owner: scenario.owner.owner_id.clone(),
        },
    ))
    .unwrap();
    let consumers = ActivityConsumers::direct(&scenario.activity).unwrap();
    let output = registry
        .get("native-probe-physical", "probe-native-source")
        .unwrap()
        .execute(
            &scenario.activity,
            &ExecutionContext {
                connection: connection.read(),
                case_root: &scenario.root,
                request: &scenario.request,
                owner: &scenario.owner,
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel,
                consumers: &consumers,
                resources: &resources,
            },
        )
        .unwrap();
    if phase == "before_seal" {
        std::process::exit(73);
    }
    let ActivityProof::Snapshot(proof) = output.proof.as_ref() else {
        panic!("native snapshot");
    };
    let Some(NativeActivityResult::Observation(observation)) = &output.native else {
        panic!("native observation");
    };
    let reference = persistence_source::analysis_results::write_analysis_result_with_scope(
        &scenario.root,
        proof.receipt(),
        &serde_json::to_value(observation).unwrap(),
        persistence_source::analysis_results::AnalysisResultScope::VerifiedPhysical,
    )
    .unwrap();
    let prepared = evidence_lineage::prepare(
        connection,
        &scenario.root,
        &scenario.owner,
        &scenario.activity,
        &output,
        &scenario.request.resource_policy,
        cancel,
    )
    .unwrap();
    let checkpoint = prepared.checkpoint().unwrap();
    std::fs::write(
        scenario.root.join("lineage-checkpoint.json"),
        serde_json::to_vec(&checkpoint).unwrap(),
    )
    .unwrap();
    if phase == "after_seal" {
        std::process::exit(73);
    }
    output.proof.with_case_fence(connection, |session| {
        session.with_immediate_tx(|tx| -> Result<(), structure_runtime::evidence_lineage::LineagePublicationError> {
    StructureReceiptRepo::new(tx)
        .insert_in_transaction(
            &StructureReceiptScope {
                owner: scenario.owner.clone(),
                source_revision: proof.receipt().source_revision.clone(),
            },
            &StoredStructureReceipt::Snapshot(proof.receipt().clone()),
        )
        .unwrap();
    let runs = StructureRunRepo::new(tx);
    let key = scenario.activity.key().unwrap();
    runs.save_checkpoint_in_transaction(&scenario.owner, &key, &RunCheckpoint {
        checkpoint_id: proof.receipt().id.clone(),
        payload: serde_json::json!({"kind":"snapshot","reference":reference,"nativeKind":"observation","analysisProfile":null}),
    }).unwrap();
    runs.save_checkpoint_in_transaction(
        &scenario.owner,
        &key,
        &RunCheckpoint {
            checkpoint_id: format!("lineage:{}", checkpoint.intent_id),
            payload: serde_json::to_value(&checkpoint).unwrap(),
        },
    )
    .unwrap();
    runs.transition_activity_in_transaction(
        &scenario.owner,
        RunActivityUpdate {
            work_key: &key,
            expected: ActivityState::Running,
            next: ActivityState::Succeeded,
            receipt: Some(&proof.receipt().id),
            failure: None,
        },
    )
    .unwrap();
    evidence_lineage::stage_in_transaction(
        tx,
        &scenario.owner,
        &scenario.activity,
        &output,
        &prepared,
    )
    .unwrap();
    if phase == "before_case_commit" {
        std::process::exit(73);
    }
            Ok(())
        })
    }).unwrap();

    if phase == "after_case_commit" {
        std::process::exit(73);
    }
    let mut recovered = prepared.into_projection().unwrap();
    if phase == "page_failure" {
        assert_page_replay(connection, scenario, &checkpoint, recovered, cancel);
        std::process::exit(73);
    }
    if phase == "first_page_busy" {
        assert_first_page_busy(connection, scenario, &checkpoint, &mut recovered, cancel);
        std::process::exit(73);
    }
    let policy = &scenario.request.resource_policy;
    let mut session = persistence_sqlite::repositories::ProjectionSession::new(
        connection,
        &scenario.owner.key.case_id,
        policy.active_work_items as usize,
        policy.page_bytes as usize,
    )
    .unwrap();
    session.lease_duration_ms = scenario.lease_ms;
    if phase == "during_projection" {
        let first = ::evidence_lineage::drain_in_session(
            connection,
            &mut recovered,
            "first-projector",
            policy,
            cancel,
            Some(1),
            &mut session,
        )
        .unwrap();
        assert_eq!(first.completed_pages, 1);
        assert!(!first.complete && first.page_count > 1);
        persistence_sqlite::test_fixtures::exit_before_projection_completion(connection, 73)
            .unwrap();
    }
    ::evidence_lineage::drain_in_session(
        connection,
        &mut recovered,
        "first-projector",
        policy,
        cancel,
        None,
        &mut session,
    )
    .unwrap();
}

fn assert_page_replay(
    connection: &mut persistence_sqlite::CaseWriteSession,
    scenario: &Scenario,
    checkpoint: &LineageCheckpoint,
    mut recovered: evidence_lineage::RecoveredLineage,
    cancel: &Arc<AtomicBool>,
) {
    let pool = source_kernel::resources::current_pool();
    let before = pool.snapshot().0;
    persistence_sqlite::test_fixtures::set_runtime_fault(
        connection,
        persistence_sqlite::test_fixtures::RuntimeFault::ProjectionPageWrite,
        true,
    )
    .unwrap();
    assert!(evidence_lineage::drain(
        connection,
        &mut recovered,
        "first-projector",
        &scenario.request.resource_policy,
        cancel,
        Some(1),
    )
    .is_err());
    let intent = EvidenceLineageRepo::new(connection)
        .projection_intent(&scenario.owner.key.case_id, &checkpoint.intent_id)
        .unwrap()
        .unwrap();
    assert_eq!(intent.progress.completed_items, 0);
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert!(evidence_lineage::drain(
        connection,
        &mut recovered,
        "first-projector",
        &scenario.request.resource_policy,
        cancel,
        Some(1),
    )
    .is_err());
    cancel.store(false, std::sync::atomic::Ordering::Release);
    persistence_sqlite::test_fixtures::set_runtime_fault(
        connection,
        persistence_sqlite::test_fixtures::RuntimeFault::ProjectionPageWrite,
        false,
    )
    .unwrap();
    let first = evidence_lineage::drain(
        connection,
        &mut recovered,
        "first-projector",
        &scenario.request.resource_policy,
        cancel,
        Some(1),
    )
    .unwrap();
    assert_eq!(first.completed_pages, 1);
    assert!(!first.complete);
    assert_cancelled_replay(connection, scenario, checkpoint, recovered, cancel, before);
}

fn assert_cancelled_replay(
    connection: &mut persistence_sqlite::CaseWriteSession,
    scenario: &Scenario,
    checkpoint: &LineageCheckpoint,
    mut recovered: evidence_lineage::RecoveredLineage,
    cancel: &Arc<AtomicBool>,
    before: source_kernel::resources::Resources,
) {
    let pool = source_kernel::resources::current_pool();
    let page_memory = scenario.request.resource_policy.page_bytes * 2;
    // The synchronous canonical drain does not queue the next page.
    assert_eq!(pool.snapshot().0, before);
    cancel.store(true, std::sync::atomic::Ordering::Release);
    assert!(evidence_lineage::drain(
        connection,
        &mut recovered,
        "first-projector",
        &scenario.request.resource_policy,
        cancel,
        Some(1),
    )
    .is_err());
    drop(recovered);
    let released = pool.snapshot().0;
    assert_eq!(released.cpu, before.cpu);
    assert_eq!(released.workers, before.workers);
    assert!(released.bytes <= before.bytes - page_memory);
    connection
        .with_immediate_tx(
            |transaction| -> persistence_sqlite::repositories::LineageRepoResult<()> {
                let repository = EvidenceLineageRepo::new(transaction);
                let intent = repository
                    .projection_intent(&scenario.owner.key.case_id, &checkpoint.intent_id)
                    .unwrap()
                    .unwrap();
                assert_eq!(intent.progress.completed_items, 1);
                repository
                    .finish_projection_in_transaction(
                        transaction,
                        intent.claim.as_ref().unwrap(),
                        &intent.progress,
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .unwrap()
                            .as_millis() as u64,
                        Some("cancelled"),
                    )
                    .unwrap();
                Ok(())
            },
        )
        .unwrap();
    cancel.store(false, std::sync::atomic::Ordering::Release);
    let mut recovered = evidence_lineage::recover(
        connection,
        &scenario.root,
        checkpoint,
        &scenario.request.resource_policy,
        cancel,
    )
    .unwrap();
    let report = evidence_lineage::drain(
        connection,
        &mut recovered,
        "first-projector",
        &scenario.request.resource_policy,
        cancel,
        None,
    )
    .unwrap();
    assert!(report.complete);
}
