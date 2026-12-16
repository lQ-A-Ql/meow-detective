#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    ActivityState, ConflictReason, RunOwner, RunState, SourceCaptureRef, SourceRevisionRef,
    StructureSubmission, TargetFailure, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptPageRequest;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureReceiptScope;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::test_fixtures::clear_coordinator_observer;
use persistence_sqlite::test_fixtures::RevisionRaceHook;
use persistence_sqlite::test_fixtures::RevisionRacePoint as RacePoint;
use persistence_sqlite::CaseWriteAccess;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use fixture::Fixture;

const RACE_TIMEOUT: Duration = Duration::from_secs(15);
const FIRST_BYTES: &[u8] = b"first actual raw evidence";
const SECOND_BYTES: &[u8] = b"independent actual raw evidence";
#[derive(Clone, Debug)]
struct RevisionUpdate {
    previous: SourceRevisionRef,
    current: SourceRevisionRef,
    run_state: RunState,
}

struct RaceGate {
    advance: SyncSender<bool>,
    committed: Mutex<Receiver<RevisionUpdate>>,
    fired: AtomicBool,
    preceding_content_reads: AtomicUsize,
}

impl RaceGate {
    fn advance_writer(&self, content_reads: usize) {
        if self
            .fired
            .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
            .is_err()
        {
            return;
        }
        self.preceding_content_reads
            .store(content_reads, Ordering::SeqCst);
        self.advance.send(true).unwrap();
        self.committed
            .lock()
            .unwrap()
            .recv_timeout(RACE_TIMEOUT)
            .unwrap();
    }
}

fn update_from_second_connection(
    connection: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    point: RacePoint,
) -> RevisionUpdate {
    let source_id = if point == RacePoint::PreparingInputs {
        "a-first".to_owned()
    } else {
        let active = StructureRunRepo::new(connection)
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap()
            .entries
            .into_iter()
            .filter(|entry| {
                entry.registration.activity.state == ActivityState::Running
                    && entry.registration.definition["work"]["operationId"]
                        == "verify-captured-range"
            })
            .map(|entry| {
                entry.registration.definition["parameters"]["source"]["sourceId"]
                    .as_str()
                    .unwrap()
                    .to_owned()
            })
            .collect::<Vec<_>>();
        assert_eq!(active.len(), 1);
        active.into_iter().next().unwrap()
    };
    let run_state = StructureRunRepo::new(connection)
        .get(&owner.key)
        .unwrap()
        .unwrap()
        .state;
    let revisions = SourceRevisionRepo::new(connection);
    let (previous, mut content) = revisions.current(&owner.key.case_id, &source_id).unwrap();
    content.metadata_identity = Some(format!("updated-during-{point:?}"));
    content.metadata_identity_status = domain::structure::DigestVerification::Recorded;
    let current = revisions
        .bind(&owner.key.case_id, &source_id, &content, true)
        .unwrap();
    RevisionUpdate {
        previous,
        current,
        run_state,
    }
}

fn assert_persisted_isolation(
    fixture: &Fixture,
    owner: &RunOwner,
    update: &RevisionUpdate,
    targets: &BTreeMap<String, String>,
    captures: &BTreeMap<String, SourceCaptureRef>,
) {
    let repository = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Partial
    );
    let page = repository
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(page.entries.len(), 2);
    let conflicted = page
        .entries
        .iter()
        .find(|result| result.target_id == targets[&update.previous.source_id])
        .unwrap();
    assert_eq!(conflicted.status, TargetStatus::Conflicted);
    assert_eq!(
        conflicted.error,
        Some(TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged
        })
    );
    assert!(conflicted.evidence_ids.is_empty());
    assert!(!conflicted.coverage.has_proven_portion().unwrap());
    let conflict_receipts = StructureReceiptRepo::new(&fixture.connection)
        .list(
            &StructureReceiptScope {
                owner: owner.clone(),
                source_revision: update.previous.clone(),
            },
            StructureReceiptPageRequest::default(),
        )
        .unwrap();
    assert!(conflict_receipts.entries.is_empty());
    assert!(conflict_receipts.next_cursor.is_none());
    assert_eq!(
        SourceRevisionRepo::new(&fixture.connection)
            .current(&owner.key.case_id, &update.previous.source_id)
            .unwrap()
            .0,
        update.current
    );
    let (independent_id, independent_capture) = captures
        .iter()
        .find(|(source, _)| source.as_str() != update.previous.source_id.as_str())
        .unwrap();
    let verified = page
        .entries
        .iter()
        .find(|result| result.target_id == targets[independent_id])
        .unwrap();
    assert_eq!(verified.status, TargetStatus::Verified);
    assert!(verified.coverage.is_complete().unwrap());
    assert_eq!(verified.evidence_ids.len(), 1);
    let receipt = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(owner, verified.evidence_ids.first().unwrap())
        .unwrap()
        .unwrap();
    let StoredStructureReceipt::Range(receipt) = receipt else {
        panic!("actual raw range has no range receipt");
    };
    let bytes = if independent_id == "a-first" {
        FIRST_BYTES
    } else {
        SECOND_BYTES
    };
    assert_eq!(receipt.source_revision, independent_capture.source);
    assert_eq!(receipt.bytes_verified, bytes.len() as u64);
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(bytes)
    );
    let activities = repository
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(activities.entries.len(), 3);
    assert_eq!(
        activities
            .entries
            .iter()
            .filter(|entry| entry.registration.activity.state == ActivityState::Succeeded)
            .count(),
        2
    );
    assert!(activities.entries.iter().any(|entry| {
        let activity = &entry.registration.activity;
        activity.target_id == conflicted.target_id
            && activity.state == ActivityState::Failed
            && activity.output_receipt.is_none()
            && activity.failure == conflicted.error
    }));
}

fn execute_revision_race(point: RacePoint) {
    let mut fixture = Fixture::new();
    let first = fixture.source("a-first", FIRST_BYTES);
    let second = fixture.source("z-second", SECOND_BYTES);
    let mut request = fixture.request(vec![first.clone(), second.clone()]);
    request.resource_policy.cpu = 1;
    request.resource_policy.readers = 1;
    let scope = source_scope_id(&request).unwrap();
    let captures = [first, second]
        .into_iter()
        .map(|capture| (capture.source.source_id.clone(), capture))
        .collect::<BTreeMap<_, _>>();
    let targets = captures
        .iter()
        .map(|(id, capture)| {
            let seed = registered_source_seed(&fixture.connection, capture, &scope).unwrap();
            (id.clone(), seed.capability.target_id)
        })
        .collect::<BTreeMap<_, _>>();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "revision-race",
        None,
    )
    .unwrap();
    let owner = creation.run.registration.owner;
    let writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    writer.set_busy_timeout(RACE_TIMEOUT).unwrap();
    let (advance, requested) = mpsc::sync_channel::<bool>(1);
    let (committed, confirmed) = mpsc::sync_channel(1);
    let writer_owner = owner.clone();
    let writer_thread = thread::spawn(move || {
        if !requested.recv_timeout(RACE_TIMEOUT).unwrap() {
            return None;
        }
        let update = update_from_second_connection(&writer, &writer_owner, point);
        committed.send(update.clone()).unwrap();
        Some(update)
    });
    let gate = Arc::new(RaceGate {
        advance,
        committed: Mutex::new(confirmed),
        fired: AtomicBool::new(false),
        preceding_content_reads: AtomicUsize::new(0),
    });
    let observed = gate.clone();
    let extension =
        RevisionRaceHook::install(&mut fixture.connection, point, move |content_reads| {
            observed.advance_writer(content_reads);
        })
        .unwrap();
    let outcome = execute_structure_run(StructureRunExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    });
    clear_coordinator_observer(&mut fixture.connection).unwrap();
    drop(extension);
    if !gate.fired.load(Ordering::SeqCst) {
        gate.advance.send(false).unwrap();
    }
    let update = writer_thread
        .join()
        .unwrap()
        .expect("race boundary was not reached");
    assert_eq!(outcome.unwrap(), RunState::Partial);
    assert_eq!(update.previous, captures[&update.previous.source_id].source);
    assert_eq!(update.current.revision, update.previous.revision + 1);
    match point {
        RacePoint::PreparingInputs => {
            assert_eq!(update.run_state, RunState::Queued);
            assert_eq!(gate.preceding_content_reads.load(Ordering::SeqCst), 1);
        }
        RacePoint::VerifyingRange => {
            assert_eq!(update.run_state, RunState::Running);
            assert!(gate.preceding_content_reads.load(Ordering::SeqCst) >= 2);
        }
        RacePoint::OpeningRangeSnapshot => {
            assert_eq!(update.run_state, RunState::Running);
            assert_eq!(gate.preceding_content_reads.load(Ordering::SeqCst), 0);
        }
    }
    assert_persisted_isolation(&fixture, &owner, &update, &targets, &captures);
}

#[test]
fn revision_change_after_input_selection_keeps_an_independent_target_readable() {
    execute_revision_race(RacePoint::PreparingInputs);
}

#[test]
fn revision_change_after_both_range_current_checks_keeps_an_independent_target_readable() {
    execute_revision_race(RacePoint::VerifyingRange);
}

#[test]
fn revision_change_inside_the_range_scope_snapshot_keeps_an_independent_target_readable() {
    execute_revision_race(RacePoint::OpeningRangeSnapshot);
}
