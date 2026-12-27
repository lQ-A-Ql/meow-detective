use crate::{btrfs_fixture as btrfs, fixture, runs};
#[path = "../support/target_control_wait.rs"]
mod wait;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use domain::structure::{
    ActivityState, ByteRange, ReadPriority, RunOwner, StructureGoal, StructureRequest,
    TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::resources::{ResourcePool, Resources};
use source_kernel::source_runtime::global_leaf_admission;
use source_kernel::source_runtime::global_work_admission as global_admission;
use structure_runtime::structure_runtime::published_source_seed;
use structure_runtime::structure_runtime::register_published_catalog;
use structure_runtime::structure_runtime::registered_registry;
use structure_runtime::structure_runtime::registered_source_seed;
use structure_runtime::structure_runtime::run;
use structure_runtime::structure_runtime::source_scope_id;
use structure_runtime::structure_runtime::CapabilityEntry;
use structure_runtime::structure_runtime::ExecutableRegistry;
use structure_runtime::structure_runtime::RuntimeStart;

use fixture::Fixture;

fn until(boundary: &str, mut condition: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !condition() {
        assert!(
            Instant::now() < deadline,
            "native activity did not reach {boundary}"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn target_activity(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    owner: &RunOwner,
    target: &str,
    operation: &str,
) -> Option<persistence_sqlite::repositories::ActivityRecord> {
    StructureRunRepo::new(connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .into_iter()
        .find(|entry| {
            entry.registration.activity.target_id == target
                && entry.registration.definition["work"]["operationId"] == operation
        })
        .map(|entry| entry.registration.activity)
}

fn cancel_waiting_target(
    path: PathBuf,
    owner: RunOwner,
    cancelled: String,
    completed: String,
    completed_operation: &'static str,
    pool: std::sync::mpsc::Receiver<wait::ReadPools>,
    start: std::sync::mpsc::SyncSender<()>,
) -> ResourcePool {
    let pools = pool.recv_timeout(Duration::from_secs(10)).unwrap();
    let connection = persistence_sqlite::CaseWriteSession::open_existing(&path).unwrap();
    until("independent completion", || {
        let Some(activity) = target_activity(&connection, &owner, &completed, completed_operation)
        else {
            return false;
        };
        assert!(
            !matches!(
                activity.state,
                ActivityState::Failed | ActivityState::Blocked | ActivityState::Cancelled
            ),
            "independent target ended before completion: {:#?}",
            StructureRunRepo::new(&connection)
                .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
                .unwrap()
                .entries
        );
        // Namespace archive registration can wait for the sibling writer to finish.
        activity.state == ActivityState::Succeeded
            && (completed_operation == "traverse-native-namespace"
                || !StructureRunRepo::new(&connection)
                    .activity_lineage_pending(&owner, &activity.work_key)
                    .unwrap())
    });
    let hold = pools
        .run
        .try_acquire(
            Resources {
                cpu: pools.run.limits().cpu,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    start.send(()).unwrap();
    until("resource wait", || {
        let admission = global_leaf_admission().snapshot();
        admission.callers > admission.active
            || global_admission().pending().unwrap()[ReadPriority::Normal as usize] > 0
    });
    StructureRunControlRepo::new(&connection)
        .cancel(
            &owner,
            &RunControlScope::Targets {
                target_ids: BTreeSet::from([cancelled.clone()]),
            },
        )
        .unwrap();
    until("target cancellation", || {
        StructureRunRepo::new(&connection)
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap()
            .entries
            .iter()
            .any(|entry| {
                entry.registration.activity.target_id == cancelled
                    && entry.registration.activity.state == ActivityState::Cancelled
            })
    });
    assert_eq!(global_leaf_admission().snapshot().callers, 0);
    assert_eq!(
        global_admission().pending().unwrap()[ReadPriority::Normal as usize],
        0
    );
    until("cancelled activity resource release", || {
        let resources = pools.activity.snapshot().0;
        !pools.activity.active() && resources.readers == 0 && resources.handles == 0
    });
    assert_eq!(pools.run.snapshot().0.cpu, pools.run.limits().cpu);
    drop(hold);
    pools.run
}

fn execute(
    fixture: &mut Fixture,
    request: StructureRequest,
    seeds: Vec<CapabilityEntry>,
    registry: ExecutableRegistry,
    completed_operation: &'static str,
) {
    let owner = runs::running(
        &fixture.connection,
        &request,
        "cancel-after-complete",
        "attempt",
        "owner",
    );
    let cancelled = request.targets[0].identity().unwrap();
    let completed = request.targets[1].identity().unwrap();
    let (pool_tx, pool_rx) = std::sync::mpsc::sync_channel(0);
    let (start_tx, start_rx) = std::sync::mpsc::sync_channel(0);
    let registry = wait::registry(
        registry,
        Arc::new(wait::BeforeRead::new(cancelled.clone(), pool_tx, start_rx)),
    );
    let cancel = Arc::new(AtomicBool::new(false));
    let path = fixture.root.path().join("app.db");
    let (report, pool) = std::thread::scope(|threads| {
        let owner_copy = owner.clone();
        let cancelled_copy = cancelled.clone();
        let completed_copy = completed.clone();
        let observer = threads.spawn(move || {
            cancel_waiting_target(
                path,
                owner_copy,
                cancelled_copy,
                completed_copy,
                completed_operation,
                pool_rx,
                start_tx,
            )
        });
        let report = run(
            RuntimeStart {
                connection: &mut fixture.connection,
                case_root: fixture.root.path(),
                request: &request,
                registry: &registry,
                owner: &owner,
                submission: &domain::structure::StructureSubmission::from_registered(&request)
                    .unwrap(),
                cancel: &cancel,
            },
            seeds,
            vec![],
        )
        .unwrap();
        (report, observer.join().unwrap())
    });
    assert_eq!(pool.snapshot().0.readers, 0);
    let peer =
        target_activity(&fixture.connection, &owner, &completed, completed_operation).unwrap();
    assert!(!StructureRunRepo::new(&fixture.connection)
        .activity_lineage_pending(&owner, &peer.work_key)
        .unwrap());
    assert!(!cancel.load(Ordering::Acquire));
    assert_eq!(report.target_results.len(), 2);
    assert_eq!(
        report
            .target_results
            .iter()
            .find(|result| result.target_id == cancelled)
            .unwrap()
            .status,
        TargetStatus::Cancelled
    );
    assert_eq!(
        report
            .target_results
            .iter()
            .find(|result| result.target_id == completed)
            .unwrap()
            .status,
        TargetStatus::Verified
    );
    assert!(report.unavailable_activities.is_empty());
    // A verified sibling retains its source scope until publication is finished.
    for guard in report.publication_guards.values() {
        guard.validate().unwrap();
    }
    drop(report.publication_guards);
    assert_eq!(pool.snapshot().0.handles, 0);
}

#[test]
fn completed_raw_range_survives_cancelling_the_other_range_while_cpu_is_unavailable() {
    let mut fixture = Fixture::new();
    let capture = fixture.source("raw", &vec![0x51; 2 * 1024 * 1024]);
    let mut request = fixture.request(vec![capture.clone()]);
    let view =
        domain::structure::canonical_identity("registered-source-view-v1", &capture).unwrap();
    request.targets = vec![
        TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(0, 1024 * 1024).unwrap(),
        },
        TargetSelector::Block {
            view_id: view,
            range: ByteRange::new(1024 * 1024, 1024 * 1024).unwrap(),
        },
    ];
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    execute(
        &mut fixture,
        request,
        vec![seed],
        registered_registry().unwrap(),
        "complete-block-target",
    );
}

#[test]
fn completed_namespace_survives_cancelling_the_other_actual_content_verifier() {
    let mut fixture = Fixture::new();
    let capture = btrfs::source(&mut fixture);
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals.insert(StructureGoal::DeepVerify);
    request.resource_policy.readers = 4;
    let locator = import_core::catalog::published_namespace_locator(
        fixture.root.path(),
        &capture.source,
        512,
        1024 * 1024,
    )
    .unwrap();
    let seed = published_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let target = |page_size| TargetSelector::Namespace {
        view_id: domain::structure::canonical_identity("native-source-view-v1", &capture).unwrap(),
        namespace_snapshot: locator.snapshot_id.clone(),
        root_id: domain::structure::canonical_identity(
            "native-catalog-namespace-root-v1",
            &(&capture, &locator.snapshot_id),
        )
        .unwrap(),
        query: domain::structure::NamespaceQuery {
            filters: BTreeSet::new(),
            fields: BTreeSet::from([
                source_kernel::source_runtime::FILE_NAMESPACE_PROJECTION.into()
            ]),
            ordering: domain::structure::NamespaceOrdering::Native {
                ordering_id: source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID.into(),
            },
            page_size,
            cursor: None,
        },
    };
    request.targets = vec![target(1), target(2)];
    let mut registry = ExecutableRegistry::new(8).unwrap();
    register_published_catalog(&mut registry).unwrap();
    execute(
        &mut fixture,
        request,
        vec![seed],
        registry,
        "traverse-native-namespace",
    );
}
