use crate::tests::{capability_index_test_ext, fixture};
#[path = "../support/worker_read_trace.rs"]
mod read_trace;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

use capability_index_test_ext::CapabilityIndexTestExt;
use domain::structure::{
    ByteRange, StructureAttemptRef, StructureGoal, StructureRequest, TargetFailure, TargetSelector,
    TargetStatus,
};
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::ResourcePool;
use source_kernel::resources::Resources;
use source_kernel::source_runtime::VerificationBatch;

use super::{
    ActivityCompletion, ActivityWorkItem, ActivityWorkerPool, SubmitError, WorkerContext,
    WorkerPoolLimits, MAX_COMPLETION_WAIT,
};
use crate::structure_runtime::{
    frontier::CapabilityIndex, registered_registry, registered_source_seed,
    run_resources::RunResources, source_scope_id, ActivityDefinition, BindingContext,
    BindingDecision, ExecutableRegistry, RuntimeError,
};
use fixture::Fixture;

impl<P: Send> ActivityWorkerPool<'_, P> {
    pub(crate) fn poll(&mut self) -> Result<Option<ActivityCompletion<P>>, RuntimeError> {
        self.wait(Duration::ZERO)
    }
}

impl<P> ActivityWorkItem<P> {
    pub(crate) fn input_proof_count(&self) -> usize {
        self.input_proofs.len()
    }
}

struct Prepared {
    owner: domain::structure::RunOwner,
    resources: RunResources,
    request: StructureRequest,
    registry: ExecutableRegistry,
    definitions: Vec<ActivityDefinition>,
    digests: BTreeMap<String, String>,
}

fn prepare(fixture: &Fixture, count: usize, source_bytes: usize) -> Prepared {
    let mut captures = Vec::new();
    let mut digests = Vec::new();
    for ordinal in 0..count {
        let bytes = vec![ordinal as u8 + 1; source_bytes];
        captures.push(fixture.source(&format!("worker-{ordinal}"), &bytes));
        digests.push(infrastructure::hashing::sha256_bytes(&bytes));
    }
    let mut request = fixture.request(captures);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    let scope = source_scope_id(&request).unwrap();
    let mut index = CapabilityIndex::new(count).unwrap();
    let mut seeds = Vec::new();
    let mut by_view = BTreeMap::new();
    for (capture, digest) in request.source_scope.iter().zip(digests) {
        let seed = registered_source_seed(&fixture.connection, capture, &scope).unwrap();
        request.targets.push(TargetSelector::Block {
            view_id: seed.capability.view_id.clone(),
            range: ByteRange::new(0, source_bytes as u64).unwrap(),
        });
        by_view.insert(seed.capability.view_id.clone(), digest);
        index.publish(seed.clone()).unwrap();
        seeds.push(seed);
    }
    let registry = registered_registry().unwrap();
    let operation = registry
        .get("registered-source", "verify-captured-range")
        .unwrap();
    let mut definitions = Vec::new();
    let mut digests = BTreeMap::new();
    for seed in seeds {
        let BindingDecision::Bound(bound) = operation
            .bind(&BindingContext {
                request: &request,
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
            panic!("real registered source did not bind");
        };
        for definition in bound {
            digests.insert(
                definition.key().unwrap(),
                by_view[definition.subject.target().unwrap().view_id()].clone(),
            );
            definitions.push(definition);
        }
    }
    Prepared {
        owner: domain::structure::RunOwner {
            key: domain::structure::RunKey {
                case_id: request.case_id.clone(),
                run_id: "worker-pool".into(),
            },
            attempt_id: "worker-attempt".into(),
            owner_id: "worker-owner".into(),
        },
        resources: RunResources::new(&request.resource_policy).unwrap(),
        request,
        registry,
        definitions,
        digests,
    }
}

fn batch() -> VerificationBatch {
    VerificationBatch::new(Some(StructureAttemptRef {
        attempt_id: "worker-attempt".into(),
        owner: "worker-owner".into(),
    }))
    .unwrap()
}

fn context<'a>(
    fixture: &'a Fixture,
    prepared: &'a Prepared,
    batch: &'a VerificationBatch,
    cancel: &'a Arc<AtomicBool>,
) -> WorkerContext<'a> {
    WorkerContext {
        case_root: fixture.root.path(),
        request: &prepared.request,
        registry: &prepared.registry,
        owner: &prepared.owner,
        batch,
        cancel,
        resources: &prepared.resources,
    }
}

fn receive<P: Send>(
    pool: &mut ActivityWorkerPool<'_, P>,
    count: usize,
) -> Vec<ActivityCompletion<P>> {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut completions = Vec::new();
    while completions.len() < count {
        assert!(
            Instant::now() < deadline,
            "real worker completion timed out"
        );
        if let Some(completion) = pool.wait(MAX_COMPLETION_WAIT).unwrap() {
            completions.push(completion);
        }
    }
    completions
}

fn admission(count: usize) -> ResourcePool {
    ResourcePool::new(Resources {
        handles: count as u64,
        ..Default::default()
    })
}

fn permit(pool: &ResourcePool) -> ResourcePermit {
    pool.try_acquire(
        Resources {
            handles: 1,
            ..Default::default()
        },
        None,
    )
    .unwrap()
}

fn occupy_cpu() -> ResourcePermit {
    let global = source_kernel::resources::global_pool();
    global
        .try_acquire(
            Resources {
                cpu: global.limits().cpu,
                ..Default::default()
            },
            None,
        )
        .unwrap()
}

#[test]
fn worker_limits_follow_request_global_capacity_and_activity_count() {
    let fixture = Fixture::new();
    let mut prepared = prepare(&fixture, 1, 4096);
    let policy = &mut prepared.request.resource_policy;
    policy.cpu = 8;
    policy.readers = 5;
    policy.handles = 3;
    policy.active_work_items = 2;
    let global = source_kernel::resources::global_pool().limits();
    let limits = WorkerPoolLimits::for_request(&prepared.request, 10_000).unwrap();
    assert_eq!(
        limits.workers() as u64,
        [
            2,
            global.cpu,
            global.readers,
            global.handles,
            global.workers
        ]
        .into_iter()
        .min()
        .unwrap()
    );
    assert_eq!(limits.capacity(), 2);
    assert_eq!(limits.input_proofs(), 3);
    let single = WorkerPoolLimits::for_request(&prepared.request, 1).unwrap();
    assert_eq!(single.workers(), 1);
    assert_eq!(single.capacity(), 1);
    assert!(matches!(
        WorkerPoolLimits::for_request(&prepared.request, 0),
        Err(RuntimeError::Capacity)
    ));
}

#[test]
fn fixed_workers_complete_real_raw_ranges_with_original_receipts() {
    let fixture = Fixture::new();
    let prepared = prepare(&fixture, 4, 1024 * 1024);
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let occupied_cpu = occupy_cpu();
    std::thread::scope(|scope| {
        let mut pool = ActivityWorkerPool::start(
            scope,
            context(&fixture, &prepared, &batch, &cancel),
            prepared.definitions.len(),
        )
        .unwrap();
        assert!(pool.poll().unwrap().is_none());
        let workers = pool.limits().workers();
        assert!(workers <= prepared.request.resource_policy.cpu as usize);
        assert!(workers <= prepared.definitions.len());
        for definition in &prepared.definitions {
            pool.try_submit(
                ActivityWorkItem::new(definition.clone(), &BTreeMap::new(), (), pool.limits())
                    .unwrap(),
            )
            .unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while pool.snapshot().running < workers {
            assert!(
                Instant::now() < deadline,
                "real activities did not enter the available workers"
            );
            std::thread::yield_now();
        }
        assert_eq!(pool.snapshot().peak_running, workers);
        assert!(pool.poll().unwrap().is_none());
        assert!(pool.wait(Duration::from_millis(1)).unwrap().is_none());
        drop(occupied_cpu);
        let completions = receive(&mut pool, prepared.definitions.len());
        let snapshot = pool.snapshot();
        assert_eq!(snapshot.workers, workers);
        assert_eq!(snapshot.outstanding, 0);
        assert!((1..=workers).contains(&snapshot.peak_running));
        assert!(snapshot.running <= workers);
        assert!(pool.drain().unwrap().is_empty());
        for completion in completions {
            let definition = prepared
                .definitions
                .iter()
                .find(|definition| definition.key().unwrap() == completion.key)
                .unwrap();
            let preparation = completion.preparation.unwrap().unwrap();
            assert!(preparation.lineage.is_some());
            let output = completion.result.unwrap();
            output.validate(definition).unwrap();
            let receipt = output.proof.read_receipt().unwrap();
            assert_eq!(receipt.output_sha256, prepared.digests[&completion.key]);
            assert_eq!(receipt.bytes_verified, 1024 * 1024);
            assert_eq!(receipt.attempt.attempt_id, "worker-attempt");
            assert_eq!(receipt.attempt.owner, "worker-owner");
        }
    });
    assert_eq!(batch.stats().unwrap().verified_bytes, 4 * 1024 * 1024);
    assert!(!cancel.load(Ordering::Acquire));
    let stored: u64 = persistence_sqlite::test_fixtures::runtime_rows(&fixture.connection)
        .map(|rows| rows.activities)
        .unwrap();
    assert_eq!(stored, 0);
}

#[test]
fn real_worker_read_allows_another_case_connection_to_commit_before_completion() {
    use persistence_sqlite::repositories::CaseRepo;

    let fixture = Fixture::new();
    let prepared = prepare(&fixture, 1, 4096);
    let (trace, observed, resume) =
        read_trace::pause_after_leaf_read(fixture.root.path(), &prepared.request.resource_policy);
    let batch = batch().with_native_trace(trace).unwrap();
    let cancel = Arc::new(AtomicBool::new(false));
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    writer.set_busy_timeout(Duration::ZERO).unwrap();
    let mut case = CaseRepo::new(&writer)
        .find_by_id(&fixture.case_id)
        .unwrap()
        .unwrap();
    case.name = "Committed during a real worker read".into();
    assert!(!fixture.connection.in_transaction());
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 1)
                .unwrap();
        let read_control = resume;
        pool.try_submit(
            ActivityWorkItem::new(
                prepared.definitions[0].clone(),
                &BTreeMap::new(),
                (),
                pool.limits(),
            )
            .unwrap(),
        )
        .unwrap();
        let read = crossbeam_channel::select! {
            recv(observed) -> read => read.expect("worker read observer disconnected"),
            recv(pool.completed.as_ref().unwrap()) -> completion => {
                let outcome = completion.map(|completion| completion.result.err());
                panic!("worker completed before its actual leaf read: {outcome:?}");
            }
        };
        assert!(read.thread_name.starts_with("structure-activity-"));
        assert_eq!(read.bytes_read, 4096);
        assert_eq!(read.stored_bytes, 4096);
        assert_eq!(pool.snapshot().running, 1);
        assert!(!fixture.connection.in_transaction());
        writer
            .with_immediate_tx(|transaction| -> Result<(), persistence_sqlite::DbError> {
                CaseRepo::new(transaction).update(&case)?;
                Ok(())
            })
            .unwrap();
        assert_eq!(
            CaseRepo::new(&fixture.connection)
                .find_by_id(&fixture.case_id)
                .unwrap()
                .unwrap()
                .name,
            case.name
        );
        assert!(!writer.in_transaction());
        assert!(pool.poll().unwrap().is_none());
        assert_eq!(batch.stats().unwrap().verified_bytes, 0);
        read_control.send(()).unwrap();
        let completion = receive(&mut pool, 1).pop().unwrap();
        let output = completion.result.unwrap();
        output.validate(&prepared.definitions[0]).unwrap();
        let receipt = output.proof.read_receipt().unwrap();
        assert_eq!(receipt.output_sha256, prepared.digests[&completion.key]);
        assert_eq!(receipt.bytes_verified, 4096);
        assert_eq!(receipt.attempt.attempt_id, prepared.owner.attempt_id);
        assert_eq!(receipt.attempt.owner, prepared.owner.owner_id);
        let mut trace = crate::structure_runtime::native_read_trace::NativeTraceReader::open(
            fixture.root.path(),
            receipt,
        )
        .unwrap()
        .unwrap();
        assert_eq!(trace.manifest().output_sha256, receipt.output_sha256);
        assert!(trace.next_page().unwrap().is_some());
        assert!(pool.drain().unwrap().is_empty());
    });
    assert_eq!(batch.stats().unwrap().verified_bytes, 4096);
}

#[test]
fn backpressure_duplicate_rejection_and_completion_preserve_resource_ownership() {
    let fixture = Fixture::new();
    let mut prepared = prepare(&fixture, 2, 4096);
    prepared.request.resource_policy.active_work_items = 1;
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = admission(2);
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 2)
                .unwrap();
        let limits = pool.limits();
        let item = |index: usize| {
            ActivityWorkItem::new(
                prepared.definitions[index].clone(),
                &BTreeMap::new(),
                permit(&resources),
                limits,
            )
            .unwrap()
        };
        let first = item(0);
        let second = item(1);
        pool.try_submit(first).unwrap();
        let SubmitError::Full(returned) = pool.try_submit(second).unwrap_err() else {
            panic!("capacity did not return the complete rejected item");
        };
        assert_eq!(returned.key(), prepared.definitions[1].key().unwrap());
        assert_eq!(resources.snapshot().0.handles, 2);
        drop(returned);
        let duplicate = ActivityWorkItem::new(
            prepared.definitions[0].clone(),
            &BTreeMap::new(),
            permit(&resources),
            pool.limits(),
        )
        .unwrap();
        assert!(matches!(
            pool.try_submit(duplicate),
            Err(SubmitError::Rejected {
                error: RuntimeError::ConflictingWork,
                ..
            })
        ));
        assert_eq!(resources.snapshot().0.handles, 1);
        let completion = receive(&mut pool, 1).pop().unwrap();
        assert!(completion.result.is_ok());
        assert_eq!(pool.snapshot().outstanding, 0);
        assert_eq!(resources.snapshot().0.handles, 1);
        drop(completion);
        assert_eq!(resources.snapshot().0.handles, 0);
        assert!(pool.drain().unwrap().is_empty());
    });
}

#[test]
fn busy_real_parser_releases_the_activity_workspace_and_reuses_the_original_work() {
    let fixture = Fixture::new();
    let prepared = prepare(&fixture, 1, 4096);
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let held = prepared
        .resources
        .pool()
        .try_acquire(
            Resources {
                bytes: prepared.resources.pool().static_limits().bytes
                    - prepared.request.resource_policy.page_bytes,
                ..Default::default()
            },
            None,
        )
        .unwrap();
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 1)
                .unwrap();
        let activity = prepared.resources.try_activity(&cancel).unwrap();
        let activity_pool = activity.pool();
        pool.try_submit(
            ActivityWorkItem::new(
                prepared.definitions[0].clone(),
                &BTreeMap::new(),
                activity,
                pool.limits(),
            )
            .unwrap()
            .with_resource_pool(activity_pool.clone()),
        )
        .unwrap();
        let completion = receive(&mut pool, 1).pop().unwrap();
        assert_eq!(completion.key, prepared.definitions[0].key().unwrap());
        assert!(
            completion
                .result
                .as_ref()
                .is_err_and(crate::structure_runtime::proof_state::is_admission_busy,),
            "real parser did not return Busy: {:?}",
            completion.result.as_ref().err()
        );
        assert!(!cancel.load(Ordering::Acquire));
        assert_eq!(batch.stats().unwrap().verified_bytes, 0);
        assert!(activity_pool.active());
        let mut after_release = prepared.resources.pool().snapshot().0;
        after_release.bytes -= prepared.request.resource_policy.page_bytes;
        drop(completion);
        assert!(!activity_pool.active());
        assert_eq!(activity_pool.snapshot().0, Resources::default());
        assert_eq!(prepared.resources.pool().snapshot().0, after_release);
        drop(held);
        let activity = prepared.resources.try_activity(&cancel).unwrap();
        let activity_pool = activity.pool();
        pool.try_submit(
            ActivityWorkItem::new(
                prepared.definitions[0].clone(),
                &BTreeMap::new(),
                activity,
                pool.limits(),
            )
            .unwrap()
            .with_resource_pool(activity_pool),
        )
        .unwrap();
        let completion = receive(&mut pool, 1).pop().unwrap();
        let output = completion.result.unwrap();
        output.validate(&prepared.definitions[0]).unwrap();
        let receipt = output.proof.read_receipt().unwrap();
        assert_eq!(receipt.output_sha256, prepared.digests[&completion.key]);
        assert_eq!(receipt.bytes_verified, 4096);
        assert_eq!(receipt.attempt.attempt_id, prepared.owner.attempt_id);
        assert_eq!(receipt.attempt.owner, prepared.owner.owner_id);
        assert!(pool.drain().unwrap().is_empty());
    });
    assert_eq!(batch.stats().unwrap().verified_bytes, 4096);
    assert!(!cancel.load(Ordering::Acquire));
}

#[test]
fn work_item_carries_only_its_real_input_proof_and_completes_the_target() {
    let fixture = Fixture::new();
    let mut prepared = prepare(&fixture, 2, 4096);
    prepared.request.resource_policy.cpu = 1;
    prepared.resources = RunResources::new(&prepared.request.resource_policy).unwrap();
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let completed_reads = std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 2)
                .unwrap();
        for definition in &prepared.definitions {
            pool.try_submit(
                ActivityWorkItem::new(definition.clone(), &BTreeMap::new(), (), pool.limits())
                    .unwrap(),
            )
            .unwrap();
        }
        pool.drain().unwrap()
    });
    let mut index = CapabilityIndex::new(4).unwrap();
    let mut proofs = BTreeMap::new();
    let mut capabilities = Vec::new();
    for completion in completed_reads {
        let output = completion.result.unwrap();
        let receipt = output.proof.read_receipt().unwrap();
        assert_eq!(receipt.bytes_verified, 4096);
        assert_eq!(receipt.output_sha256, prepared.digests[&completion.key]);
        for capability in output.capabilities {
            proofs.insert(capability.capability.id.clone(), output.proof.clone());
            index.publish(capability.clone()).unwrap();
            capabilities.push(capability);
        }
    }
    let operation = prepared
        .registry
        .get("registered-source", "complete-block-target")
        .unwrap();
    let BindingDecision::Bound(definitions) = operation
        .bind(&BindingContext {
            request: &prepared.request,
            admitted_captures: &prepared
                .request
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
            changed: &capabilities[0],
            capabilities: &index,
            source_queries: None,
        })
        .unwrap()
    else {
        panic!("verified block capability did not bind");
    };
    let needed = &proofs[&capabilities[0].capability.id];
    let unrelated = &proofs[&capabilities[1].capability.id];
    let needed_count = Arc::strong_count(needed);
    let unrelated_count = Arc::strong_count(unrelated);
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 1)
                .unwrap();
        let item =
            ActivityWorkItem::new(definitions[0].clone(), &proofs, (), pool.limits()).unwrap();
        assert_eq!(item.input_proof_count(), 1);
        assert_eq!(Arc::strong_count(needed), needed_count + 1);
        assert_eq!(Arc::strong_count(unrelated), unrelated_count);
        pool.try_submit(item).unwrap();
        let completion = pool.drain().unwrap().pop().unwrap();
        let output = completion.result.unwrap();
        output.validate(&definitions[0]).unwrap();
        assert_eq!(output.target_results[0].status, TargetStatus::Verified);
        assert_eq!(output.proof.id(), needed.id());
    });
    assert_eq!(Arc::strong_count(needed), needed_count);
    assert_eq!(Arc::strong_count(unrelated), unrelated_count);
}

#[test]
fn stop_drains_real_work_and_releases_all_admitted_permits() {
    let fixture = Fixture::new();
    let prepared = prepare(&fixture, 4, 1024 * 1024);
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = admission(5);
    let occupied_cpu = occupy_cpu();
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 4)
                .unwrap();
        for definition in &prepared.definitions {
            pool.try_submit(
                ActivityWorkItem::new(
                    definition.clone(),
                    &BTreeMap::new(),
                    permit(&resources),
                    pool.limits(),
                )
                .unwrap(),
            )
            .unwrap();
        }
        pool.stop();
        assert!(cancel.load(Ordering::Acquire));
        let rejected = ActivityWorkItem::new(
            prepared.definitions[0].clone(),
            &BTreeMap::new(),
            permit(&resources),
            pool.limits(),
        )
        .unwrap();
        let SubmitError::Stopped(returned) = pool.try_submit(rejected).unwrap_err() else {
            panic!("stopped pool accepted additional work");
        };
        assert_eq!(resources.snapshot().0.handles, 5);
        drop(returned);
        let completions = pool.drain().unwrap();
        assert_eq!(completions.len(), 4);
        for completion in &completions {
            assert!(matches!(
                &completion.result,
                Err(RuntimeError::Target(TargetFailure::Cancelled { .. }))
            ));
        }
        assert_eq!(resources.snapshot().0.handles, 4);
        drop(completions);
        assert_eq!(resources.snapshot().0.handles, 0);
    });
    drop(occupied_cpu);
    assert_eq!(batch.stats().unwrap().verified_bytes, 0);
    drop(batch);
    for ordinal in 0..4 {
        std::fs::remove_file(fixture.root.path().join(format!("worker-{ordinal}.raw"))).unwrap();
    }
}

#[test]
fn real_operation_invariant_failure_is_preserved_and_stops_queued_work() {
    let fixture = Fixture::new();
    let mut prepared = prepare(&fixture, 2, 4096);
    prepared.request.resource_policy.cpu = 1;
    prepared.definitions[0].parameters = serde_json::Value::Null;
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = admission(2);
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 2)
                .unwrap();
        let first = ActivityWorkItem::new(
            prepared.definitions[0].clone(),
            &BTreeMap::new(),
            permit(&resources),
            pool.limits(),
        )
        .unwrap();
        pool.try_submit(first).unwrap();
        let second = ActivityWorkItem::new(
            prepared.definitions[1].clone(),
            &BTreeMap::new(),
            permit(&resources),
            pool.limits(),
        )
        .unwrap();
        let accepted = match pool.try_submit(second) {
            Ok(()) => 2,
            Err(SubmitError::Stopped(item)) => {
                drop(item);
                1
            }
            Err(error) => panic!("unexpected submission result: {error:?}"),
        };
        let completions = pool.drain().unwrap();
        assert_eq!(completions.len(), accepted);
        let mut outcomes = completions.into_iter();
        assert!(matches!(
            outcomes.next().unwrap().result,
            Err(RuntimeError::InvalidDefinition)
        ));
        if let Some(completion) = outcomes.next() {
            assert!(matches!(
                completion.result,
                Err(RuntimeError::Target(TargetFailure::Cancelled { .. }))
            ));
        }
    });
    assert!(cancel.load(Ordering::Acquire));
    assert_eq!(resources.snapshot().0.handles, 0);
}

#[test]
fn dropping_a_pool_discards_completed_messages_and_releases_their_permits() {
    let fixture = Fixture::new();
    let prepared = prepare(&fixture, 2, 4096);
    let batch = batch();
    let cancel = Arc::new(AtomicBool::new(false));
    let resources = admission(2);
    std::thread::scope(|scope| {
        let mut pool =
            ActivityWorkerPool::start(scope, context(&fixture, &prepared, &batch, &cancel), 2)
                .unwrap();
        for definition in &prepared.definitions {
            pool.try_submit(
                ActivityWorkItem::new(
                    definition.clone(),
                    &BTreeMap::new(),
                    permit(&resources),
                    pool.limits(),
                )
                .unwrap(),
            )
            .unwrap();
        }
        let deadline = Instant::now() + Duration::from_secs(20);
        while pool.completed.as_ref().unwrap().len() < 2 {
            assert!(Instant::now() < deadline, "real completion queue timed out");
            std::thread::yield_now();
        }
        assert_eq!(resources.snapshot().0.handles, 2);
        drop(pool);
        assert_eq!(resources.snapshot().0.handles, 0);
    });
}
