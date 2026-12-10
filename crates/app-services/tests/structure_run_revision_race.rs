#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeMap,
    ffi::{c_char, c_int},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
        Arc, Mutex,
    },
    thread,
    time::Duration,
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{
    ActivityState, ConflictReason, RunOwner, RunState, SourceCaptureRef, SourceRevisionRef,
    StructureSubmission, TargetFailure, TargetStatus,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_receipt_repo::{
        StoredStructureReceipt, StructureReceiptPageRequest, StructureReceiptRepo,
        StructureReceiptScope,
    },
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use rusqlite::{
    auto_extension::{cancel_auto_extension, init_auto_extension, register_auto_extension},
    ffi,
    hooks::{AuthAction, AuthContext, Authorization, TransactionOperation},
    params, Connection,
};
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use fixture::Fixture;

const RACE_TIMEOUT: Duration = Duration::from_secs(15);
const FIRST_BYTES: &[u8] = b"first actual raw evidence";
const SECOND_BYTES: &[u8] = b"independent actual raw evidence";
static ACTIVE_RACE: Mutex<Option<Arc<RaceGate>>> = Mutex::new(None);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum RacePoint {
    PreparingInputs,
    VerifyingRange,
    OpeningRangeSnapshot,
}

#[derive(Clone, Debug)]
struct RevisionUpdate {
    previous: SourceRevisionRef,
    current: SourceRevisionRef,
    run_state: String,
}

struct RaceGate {
    point: RacePoint,
    database_path: String,
    advance: SyncSender<bool>,
    committed: Mutex<Receiver<RevisionUpdate>>,
    armed: AtomicBool,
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

struct ExtensionRegistration;

impl ExtensionRegistration {
    fn install(gate: Arc<RaceGate>) -> Self {
        let mut active = ACTIVE_RACE.lock().unwrap();
        assert!(active.is_none());
        *active = Some(gate);
        // SAFETY: the callback only installs an authorizer on the supplied handle.
        // It never opens a database or changes the automatic extension registry.
        unsafe { register_auto_extension(initialize_race_connection) }.unwrap();
        Self
    }
}

impl Drop for ExtensionRegistration {
    fn drop(&mut self) {
        drop(ACTIVE_RACE.lock().unwrap().take());
        assert!(cancel_auto_extension(initialize_race_connection));
    }
}

unsafe extern "C" fn initialize_race_connection(
    database: *mut ffi::sqlite3,
    error_message: *mut *mut c_char,
    _: *const ffi::sqlite3_api_routines,
) -> c_int {
    // SAFETY: SQLite supplies a live connection and error-message output pointer.
    // init_auto_extension creates a non-owning wrapper and contains callback panics.
    unsafe { init_auto_extension(database, error_message, install_reader_authorizer) }
}

fn install_reader_authorizer(mut connection: Connection) -> rusqlite::Result<()> {
    let Some(gate) = ACTIVE_RACE.lock().unwrap().clone() else {
        return Ok(());
    };
    if connection.path() != Some(gate.database_path.as_str())
        || !connection.is_readonly(rusqlite::MAIN_DB)?
        || !std::thread::current()
            .name()
            .is_some_and(|name| name.starts_with("structure-activity-"))
    {
        return Ok(());
    }
    let mut content_reads = 0;
    connection.authorizer(Some(move |context: AuthContext<'_>| {
        match context.action {
            AuthAction::Read {
                table_name: "source_revisions",
                column_name: "content_json",
            } => content_reads += 1,
            AuthAction::Transaction {
                operation: TransactionOperation::Begin,
            } if gate.armed.load(Ordering::SeqCst) => {
                let selected = match gate.point {
                    RacePoint::VerifyingRange => content_reads >= 2,
                    RacePoint::OpeningRangeSnapshot => content_reads == 0,
                    RacePoint::PreparingInputs => false,
                };
                if selected {
                    gate.advance_writer(content_reads);
                }
            }
            _ => {}
        }
        Authorization::Allow
    }))?;
    Ok(())
}

fn install_coordinator_authorizer(connection: &mut Connection, gate: Arc<RaceGate>) {
    let mut content_reads = 0;
    connection
        .authorizer(Some(move |context: AuthContext<'_>| {
            match context.action {
                AuthAction::Read {
                    table_name: "source_revisions",
                    column_name: "content_json",
                } => {
                    content_reads += 1;
                    if gate.point == RacePoint::PreparingInputs && gate.armed.load(Ordering::SeqCst)
                    {
                        gate.advance_writer(content_reads);
                    }
                }
                AuthAction::Insert {
                    table_name: "structure_run_attempt_selections",
                } => gate.armed.store(true, Ordering::SeqCst),
                AuthAction::Update {
                    table_name: "structure_runs",
                    column_name: "state",
                } => gate.armed.store(true, Ordering::SeqCst),
                _ => {}
            }
            Authorization::Allow
        }))
        .unwrap();
}

fn update_from_second_connection(
    connection: &Connection,
    owner: &RunOwner,
    point: RacePoint,
) -> RevisionUpdate {
    let source_id = if point == RacePoint::PreparingInputs {
        "a-first".to_owned()
    } else {
        let mut statement = connection
            .prepare(
                "SELECT json_extract(definition.definition_json,'$.parameters.source.sourceId')
                 FROM structure_run_activity_links AS link
                 JOIN structure_run_activity_definitions AS definition
                    ON definition.case_id=link.case_id AND definition.run_id=link.run_id
                    AND definition.work_key=link.work_key
                 JOIN structure_activities AS activity
                    ON activity.case_id=link.case_id AND activity.run_id=link.activity_run_id
                    AND activity.work_key=link.work_key
                 WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND activity.state='running'
                    AND json_extract(definition.definition_json,'$.work.operationId')='verify-captured-range'",
            )
            .unwrap();
        let active = statement
            .query_map(
                params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
                |row| row.get::<_, String>(0),
            )
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap();
        assert_eq!(active.len(), 1);
        active.into_iter().next().unwrap()
    };
    let run_state: String = connection
        .query_row(
            "SELECT state FROM structure_runs WHERE case_id=?1 AND run_id=?2",
            params![owner.key.case_id, owner.key.run_id],
            |row| row.get(0),
        )
        .unwrap();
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
    let writer = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    writer.busy_timeout(RACE_TIMEOUT).unwrap();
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
        point,
        database_path: fixture.connection.path().unwrap().to_owned(),
        advance,
        committed: Mutex::new(confirmed),
        armed: AtomicBool::new(false),
        fired: AtomicBool::new(false),
        preceding_content_reads: AtomicUsize::new(0),
    });
    let extension = ExtensionRegistration::install(gate.clone());
    install_coordinator_authorizer(&mut fixture.connection, gate.clone());
    let outcome = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    });
    fixture
        .connection
        .authorizer(None::<fn(AuthContext<'_>) -> Authorization>)
        .unwrap();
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
            assert_eq!(update.run_state, "queued");
            assert_eq!(gate.preceding_content_reads.load(Ordering::SeqCst), 1);
        }
        RacePoint::VerifyingRange => {
            assert_eq!(update.run_state, "running");
            assert!(gate.preceding_content_reads.load(Ordering::SeqCst) >= 2);
        }
        RacePoint::OpeningRangeSnapshot => {
            assert_eq!(update.run_state, "running");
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
