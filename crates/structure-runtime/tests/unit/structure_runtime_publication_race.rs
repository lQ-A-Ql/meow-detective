use crate as structure_runtime;
#[path = "../support/capability_index_test_ext.rs"]
mod capability_index_test_ext;
#[path = "../support/core_runtime_fixture.rs"]
mod fixture;
#[path = "../support/structure_layer_fixture.rs"]
mod layers;
#[path = "../support/structure_runtime_run.rs"]
mod runs;

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{
    ActivityState, ConflictReason, RunOwner, SourceCaptureRef, StructureAttemptRef,
    StructureRequest, TargetFailure, TargetStatus,
};
use persistence_sqlite::repositories::{
    structure_activity_repo::{ActivityRecord, StructureActivityRepo},
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo, StructureReceiptScope},
    structure_run_repo::{RunActivityRegistration, RunActivityUpdate, StructureRunRepo},
};
use rusqlite::{functions::FunctionFlags, Connection, TransactionBehavior};
use source_kernel::source_runtime::{
    read_scope::SourceReadScope, verification::VerificationBatch, SourcePublicationLease,
};
use structure_runtime::structure_runtime::{
    frontier::{self, CapabilityIndex},
    registered_registry, registered_source_seed, run,
    run_resources::RunResources,
    source_scope_id,
    target_control::ActivityConsumers,
    ActivityDefinition, ActivityOutput, ActivityProof, BindingContext, BindingDecision,
    ExecutableDescriptor, ExecutableRegistry, ExecutionContext, RuntimeError, RuntimeStart,
    StructureOperation,
};

use fixture::Fixture;
#[path = "../support/namespace_processing.rs"]
mod namespace_processing;
use namespace_processing::validate_namespace_for_processing;

const RUN: &str = "publication-race";
const ATTEMPT: &str = "publication-attempt";
const OWNER: &str = "publication-owner";
const RANGE_OPERATION: &str = "verify-captured-range";

#[test]
fn one_commit_guard_checks_each_real_input_after_its_receipt_is_released() {
    for revoked in ["first", "second"] {
        let fixture = Fixture::new();
        let first = fixture.source("first", b"first verified physical input");
        let second = fixture.source("second", b"second verified physical input");
        let output =
            layers::logical_source(&fixture, "output", &[("report.txt", b"output metadata")]);
        let (_, _, first_output) = range_output(&fixture, &first);
        let (_, _, second_output) = range_output(&fixture, &second);
        let snapshot = validate_namespace_for_processing(
            fixture.root.path(),
            &output.source,
            &AtomicBool::new(false),
        )
        .unwrap();
        let guards = vec![
            first_output.proof.publication_guard(),
            second_output.proof.publication_guard(),
            snapshot.publication_guard(),
        ];
        drop(first_output);
        drop(second_output);
        let fence = source_kernel::source_runtime::lease::SourcePublicationFence::for_guards(
            &fixture.connection,
            guards,
        )
        .unwrap();
        let transaction = rusqlite::Transaction::new_unchecked(
            &fixture.connection,
            TransactionBehavior::Immediate,
        )
        .unwrap();
        transaction
            .execute("UPDATE cases SET notes='guarded publication'", [])
            .unwrap();
        source_kernel::source_runtime::invalidate_source(&fixture.case_id.0, revoked);
        snapshot.validate().unwrap();
        assert_commit_hook_rejection(transaction.commit().unwrap_err());
        assert!(fixture.connection.is_autocommit());
        let observer =
            persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
        let notes: Option<String> = observer
            .query_row("SELECT notes FROM cases", [], |row| row.get(0))
            .unwrap();
        assert!(notes.is_none());
        drop(fence);
        observer
            .execute("UPDATE cases SET notes='independent commit'", [])
            .unwrap();
    }
}

fn range_output(
    fixture: &Fixture,
    capture: &SourceCaptureRef,
) -> (StructureRequest, ActivityDefinition, ActivityOutput) {
    let request = fixture.request(vec![capture.clone()]);
    let definition = range_definition(fixture, capture, &request);
    let registry = registered_registry().unwrap();
    let operation = registry.get("registered-source", RANGE_OPERATION).unwrap();
    let batch = VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: ATTEMPT.into(),
        owner: OWNER.into(),
    }))
    .unwrap();
    let resources = RunResources::new(&request.resource_policy).unwrap();
    let _resource_scope = resources.enter();
    let consumers = ActivityConsumers::direct(&definition).unwrap();
    let output = operation
        .execute(
            &definition,
            &ExecutionContext {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                owner: &RunOwner {
                    key: domain::structure::RunKey {
                        case_id: request.case_id.clone(),
                        run_id: RUN.into(),
                    },
                    attempt_id: ATTEMPT.into(),
                    owner_id: OWNER.into(),
                },
                batch: &batch,
                input_proofs: &BTreeMap::new(),
                cancel: &Arc::new(AtomicBool::new(false)),
                resources: &resources,
                consumers: &consumers,
            },
        )
        .unwrap();
    output.validate(&definition).unwrap();
    (request, definition, output)
}

fn range_definition(
    fixture: &Fixture,
    capture: &SourceCaptureRef,
    request: &StructureRequest,
) -> ActivityDefinition {
    let seed = registered_source_seed(
        &fixture.connection,
        capture,
        &source_scope_id(request).unwrap(),
    )
    .unwrap();
    let mut index = CapabilityIndex::new(8).unwrap();
    index.publish(seed.clone()).unwrap();
    let registry = registered_registry().unwrap();
    let operation = registry.get("registered-source", RANGE_OPERATION).unwrap();
    let BindingDecision::Bound(mut definitions) = operation
        .bind(&BindingContext {
            request,
            admitted_captures: &request
                .source_scope
                .iter()
                .map(|capture| {
                    (
                        domain::structure::canonical_identity("source-capture-v1", capture)
                            .unwrap(),
                        capture.clone(),
                    )
                })
                .collect(),
            changed: &seed,
            capabilities: &index,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("real RAW source did not bind");
    };
    assert_eq!(definitions.len(), 1);
    definitions.remove(0)
}

fn running_record(
    connection: &Connection,
    request: &StructureRequest,
    definition: &ActivityDefinition,
) -> (RunOwner, ActivityRecord) {
    let owner = runs::running(connection, request, RUN, ATTEMPT, OWNER);
    let mut record = ActivityRecord {
        case_id: request.case_id.clone(),
        run_id: owner.activity_run_id().unwrap(),
        work_key: definition.key().unwrap(),
        attempt_id: ATTEMPT.into(),
        owner_id: OWNER.into(),
        definition_sha256: definition.definition_digest().unwrap(),
        input_capability_ids: definition.work.input_capability_versions.clone(),
        target_id: definition.subject.identity().unwrap(),
        state: ActivityState::Pending,
        output_receipt: None,
        failure: None,
    };
    let repository = StructureRunRepo::new(connection);
    assert_eq!(
        repository
            .register_activities(
                &owner,
                &[RunActivityRegistration {
                    activity: record.clone(),
                    definition: serde_json::to_value(definition).unwrap(),
                    dependencies: definition.dependencies.clone(),
                }],
            )
            .unwrap(),
        1
    );
    for state in [
        ActivityState::Ready,
        ActivityState::Admitted,
        ActivityState::Running,
    ] {
        repository
            .transition_activity(
                &owner,
                RunActivityUpdate {
                    work_key: &record.work_key,
                    expected: record.state,
                    next: state,
                    receipt: None,
                    failure: None,
                },
            )
            .unwrap();
        record.state = state;
    }
    (owner, record)
}

fn assert_commit_hook_rejection(error: rusqlite::Error) {
    assert!(matches!(
        error,
        rusqlite::Error::SqliteFailure(error, _)
            if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_COMMITHOOK
    ));
}

#[test]
fn real_raw_receipt_fence_rejects_revocation_after_the_last_validation_and_terminal_cas() {
    let fixture = Fixture::new();
    let capture = fixture.source("fenced-raw", b"real RAW bytes protected at SQLite commit");
    let (request, definition, output) = range_output(&fixture, &capture);
    let (owner, record) = running_record(&fixture.connection, &request, &definition);
    let before = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    let publication = SourcePublicationLease::acquire_verified_scope(
        SourceReadScope::acquire(fixture.root.path(), &capture.source).unwrap(),
    )
    .unwrap();
    let writer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let fence = output.proof.fence_connection(&writer);
    publication.validate().unwrap();
    let transaction =
        rusqlite::Transaction::new_unchecked(&writer, TransactionBehavior::Immediate).unwrap();
    let receipt_scope = StructureReceiptScope {
        owner: owner.clone(),
        source_revision: capture.source.clone(),
    };
    StructureReceiptRepo::new(&transaction)
        .insert_in_transaction(
            &receipt_scope,
            &StoredStructureReceipt::Range(output.proof.read_receipt().unwrap().clone()),
        )
        .unwrap();
    StructureRunRepo::new(&transaction)
        .transition_activity_in_transaction(
            &owner,
            RunActivityUpdate {
                work_key: &record.work_key,
                expected: ActivityState::Running,
                next: ActivityState::Succeeded,
                receipt: Some(output.proof.id()),
                failure: None,
            },
        )
        .unwrap();
    assert_eq!(
        StructureActivityRepo::new(&fixture.connection)
            .get(&record.case_id, &record.run_id, &record.work_key)
            .unwrap(),
        Some(record.clone())
    );
    output.proof.validate().unwrap();
    drop(output);
    source_kernel::source_runtime::invalidate_source(
        &capture.source.case_id,
        &capture.source.source_id,
    );
    assert_commit_hook_rejection(transaction.commit().unwrap_err());
    assert!(writer.is_autocommit());
    assert_eq!(
        StructureActivityRepo::new(&fixture.connection)
            .get(&record.case_id, &record.run_id, &record.work_key)
            .unwrap(),
        Some(record)
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap(),
        before
    );
    assert!(StructureReceiptRepo::new(&fixture.connection)
        .list(&receipt_scope, Default::default())
        .unwrap()
        .entries
        .is_empty());
    drop(fence);
    writer
        .execute(
            "UPDATE cases SET notes='publication fence released' WHERE id=?1",
            [&request.case_id],
        )
        .unwrap();
}

#[test]
fn snapshot_activity_fence_uses_the_existing_scope_and_rejects_a_second_connection_commit() {
    let fixture = Fixture::new();
    let capture = layers::logical_source(
        &fixture,
        "snapshot-fence",
        &[("evidence/a.txt", b"actual logical evidence bytes")],
    );
    let proof = ActivityProof::Snapshot(Box::new(
        validate_namespace_for_processing(
            fixture.root.path(),
            &capture.source,
            &AtomicBool::new(false),
        )
        .unwrap(),
    ));
    let publication = SourcePublicationLease::acquire_verified_scope(
        SourceReadScope::acquire(fixture.root.path(), &capture.source).unwrap(),
    )
    .unwrap();
    let writer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let fence = proof.fence_connection(&writer);
    publication.validate().unwrap();
    let transaction = writer.unchecked_transaction().unwrap();
    transaction
        .execute(
            "UPDATE cases SET notes='uncommitted snapshot output' WHERE id=?1",
            [&fixture.case_id.0],
        )
        .unwrap();
    proof.validate().unwrap();
    drop(proof);
    source_kernel::source_runtime::invalidate_source(
        &capture.source.case_id,
        &capture.source.source_id,
    );
    assert_commit_hook_rejection(transaction.commit().unwrap_err());
    let notes: Option<String> = fixture
        .connection
        .query_row(
            "SELECT notes FROM cases WHERE id=?1",
            [&fixture.case_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(notes, None);
    drop(fence);
}

#[test]
fn revoked_success_transaction_never_publishes_its_capability_or_runs_its_dependent() {
    let fixture = Fixture::new();
    let capture = fixture.source("raced-raw", b"RAW source revoked during terminal CAS");
    let independent = fixture.source("independent", b"independent RAW bytes");
    let request = fixture.request(vec![capture.clone(), independent.clone()]);
    let definition = range_definition(&fixture, &capture, &request);
    let work_key = definition.key().unwrap();
    let case_id = capture.source.case_id.clone();
    let source_id = capture.source.source_id.clone();
    let revocations = Arc::new(AtomicUsize::new(0));
    let calls = Arc::clone(&revocations);
    fixture
        .connection
        .create_scalar_function(
            "revoke_publication_input",
            1,
            FunctionFlags::SQLITE_UTF8,
            move |context| {
                if context.get::<String>(0)? == work_key {
                    calls.fetch_add(1, Ordering::AcqRel);
                    source_kernel::source_runtime::invalidate_source(&case_id, &source_id);
                }
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER revoke_succeeded_input
             AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
             BEGIN SELECT revoke_publication_input(NEW.work_key); END;",
        )
        .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&capture, &independent]
        .into_iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let registry = registered_registry().unwrap();
    let owner = runs::running(&fixture.connection, &request, RUN, ATTEMPT, OWNER);
    let activity_run_id = owner.activity_run_id().unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
    .unwrap();
    assert_eq!(revocations.load(Ordering::Acquire), 1);
    assert_eq!(report.activities.len(), 3);
    let failed = report
        .activities
        .iter()
        .find(|activity| activity.work_key == definition.key().unwrap())
        .unwrap();
    assert_eq!(failed.state, ActivityState::Failed);
    assert_eq!(failed.output_receipt, None);
    assert_eq!(
        failed.failure,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert_eq!(
        report
            .activities
            .iter()
            .filter(|activity| activity.state == ActivityState::Succeeded)
            .count(),
        2
    );
    assert_eq!(
        report
            .target_results
            .iter()
            .filter(|result| result.status == TargetStatus::Verified)
            .count(),
        1
    );
    let observer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    assert_eq!(
        StructureActivityRepo::new(&observer)
            .get(&request.case_id, &activity_run_id, &failed.work_key)
            .unwrap()
            .as_ref(),
        Some(failed)
    );
    assert!(fixture.connection.is_autocommit());
}

#[test]
fn successful_activity_transactions_hide_uncommitted_receipts_from_a_second_connection() {
    let fixture = Fixture::new();
    let capture = fixture.source(
        "committed-raw",
        b"actual RAW bytes for successful publication",
    );
    let request = fixture.request(vec![capture.clone()]);
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let owner = runs::running(&fixture.connection, &request, RUN, ATTEMPT, OWNER);
    let activity_run_id = owner.activity_run_id().unwrap();
    let observer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let observations = Arc::new(AtomicUsize::new(0));
    let observed = Arc::clone(&observations);
    let observed_run = activity_run_id.clone();
    fixture
        .connection
        .create_scalar_function(
            "observe_uncommitted_success",
            1,
            FunctionFlags::SQLITE_UTF8,
            move |context| {
                let key = context.get::<String>(0)?;
                let prior: (String, Option<String>) = observer.query_row(
                    "SELECT state,output_receipt FROM structure_activities
                     WHERE run_id=?1 AND work_key=?2",
                    rusqlite::params![observed_run, key],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )?;
                assert_eq!(prior, ("running".into(), None));
                observed.fetch_add(1, Ordering::AcqRel);
                Ok(0i64)
            },
        )
        .unwrap();
    fixture
        .connection
        .execute_batch(
            "CREATE TEMP TRIGGER observe_succeeded_input
             AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
             BEGIN SELECT observe_uncommitted_success(NEW.work_key); END;",
        )
        .unwrap();
    let registry = registered_registry().unwrap();
    let report = run(
        RuntimeStart {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &domain::structure::StructureSubmission::from_registered(&request).unwrap(),
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap();
    assert_eq!(observations.load(Ordering::Acquire), 2);
    assert_eq!(report.activities.len(), 2);
    assert!(report.activities.iter().all(|activity| {
        activity.state == ActivityState::Succeeded && activity.output_receipt.is_some()
    }));
    assert_eq!(report.target_results.len(), 1);
    assert_eq!(report.target_results[0].status, TargetStatus::Verified);
}

struct ForeignOwnerRange {
    attempt: &'static str,
    owner: &'static str,
    revoke_after_read: bool,
}

impl StructureOperation for ForeignOwnerRange {
    fn descriptor(&self) -> ExecutableDescriptor {
        registered_registry()
            .unwrap()
            .get("registered-source", RANGE_OPERATION)
            .unwrap()
            .descriptor()
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        registered_registry()
            .unwrap()
            .get("registered-source", RANGE_OPERATION)
            .unwrap()
            .bind(context)
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let batch = VerificationBatch::new(Some(StructureAttemptRef {
            attempt_id: self.attempt.into(),
            owner: self.owner.into(),
        }))?;
        let output = registered_registry()
            .unwrap()
            .get("registered-source", RANGE_OPERATION)
            .unwrap()
            .execute(
                activity,
                &ExecutionContext {
                    connection: context.connection,
                    case_root: context.case_root,
                    request: context.request,
                    owner: &RunOwner {
                        key: context.owner.key.clone(),
                        attempt_id: self.attempt.into(),
                        owner_id: self.owner.into(),
                    },
                    batch: &batch,
                    input_proofs: context.input_proofs,
                    cancel: context.cancel,
                    resources: context.resources,
                    consumers: context.consumers,
                },
            )?;
        output.validate(activity)?;
        if self.revoke_after_read {
            let source = output.proof.source_revision();
            source_kernel::source_runtime::invalidate_source(&source.case_id, &source.source_id);
        }
        Ok(output)
    }
}

#[test]
fn real_receipts_from_foreign_owners_or_attempts_are_rejected_before_revoked_input_validation() {
    for (attempt, owner) in [(ATTEMPT, "foreign-owner"), ("foreign-attempt", OWNER)] {
        for revoke_after_read in [false, true] {
            let fixture = Fixture::new();
            let capture = fixture.source("foreign-receipt", b"real RAW bytes for foreign receipt");
            let request = fixture.request(vec![capture.clone()]);
            let seed = registered_source_seed(
                &fixture.connection,
                &capture,
                &source_scope_id(&request).unwrap(),
            )
            .unwrap();
            let mut registry = ExecutableRegistry::new(1).unwrap();
            registry
                .register(Box::new(ForeignOwnerRange {
                    attempt,
                    owner,
                    revoke_after_read,
                }))
                .unwrap();
            let current = runs::running(&fixture.connection, &request, RUN, ATTEMPT, OWNER);
            let activity_run_id = current.activity_run_id().unwrap();
            let result = run(
                RuntimeStart {
                    connection: &fixture.connection,
                    case_root: fixture.root.path(),
                    request: &request,
                    registry: &registry,
                    owner: &current,
                    submission: &domain::structure::StructureSubmission::from_registered(&request)
                        .unwrap(),
                    cancel: &Arc::new(AtomicBool::new(false)),
                },
                vec![seed],
                vec![],
            );
            assert!(matches!(result, Err(RuntimeError::InvalidOutput)));
            let observer =
                persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
            let (count, receipts): (u64, u64) = observer
                .query_row(
                    "SELECT COUNT(*),COUNT(output_receipt) FROM structure_activities
                     WHERE case_id=?1 AND run_id=?2 AND state='running' AND owner_id=?3",
                    rusqlite::params![request.case_id, activity_run_id, current.owner_id],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .unwrap();
            assert_eq!((count, receipts), (1, 0));
        }
    }
}
