#[path = "structure_goal_native_namespace_witness.rs"]
mod native_namespace_witness;

use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use domain::structure::{
    canonical_identity, ByteRange, StructureGoal, StructureSubmission, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::{ReportIdentity, RequestIdentity};
use crate::{
    structure_runtime::{
        registered_registry, registered_source_seed, run, source_scope_id,
        target_control::DemandPlan, ActivityDag, ActivityDefinition, RuntimeStart,
    },
    tests::{fixture::Fixture, runs},
};

#[test]
fn actual_range_reports_keep_each_consumer_bound_to_its_own_recorded_work_and_receipts() {
    let mut fixture = Fixture::new();
    let first = fixture.source("first-report", b"first actual evidence bytes");
    let second = fixture.source("second-report", b"other actual evidence bytes");
    let mut request = fixture.request(vec![first.clone(), second.clone()]);
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    request.targets = [&first, &second]
        .into_iter()
        .map(|capture| TargetSelector::Block {
            view_id: canonical_identity("registered-source-view-v1", capture).unwrap(),
            range: ByteRange::new(1, 8).unwrap(),
        })
        .collect();
    let registry = registered_registry().unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&first, &second]
        .into_iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let owner = runs::running(
        &fixture.connection,
        &request,
        "report-index",
        "attempt",
        "owner",
    );
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            registry: &registry,
            owner: &owner,
            submission: &submission,
            cancel: &Arc::default(),
        },
        seeds,
        vec![],
    )
    .unwrap();
    let repository = StructureRunRepo::new(&fixture.connection);
    let definitions = report
        .activities
        .iter()
        .map(|activity| {
            let stored = repository
                .get_activity(&owner.key, &owner.attempt_id, &activity.work_key)
                .unwrap()
                .unwrap();
            assert_eq!(stored.registration.activity, *activity);
            serde_json::from_value::<ActivityDefinition>(stored.registration.definition).unwrap()
        })
        .collect();
    let mut dag = ActivityDag::new(16, 64).unwrap();
    dag.insert_with_completed(definitions, &BTreeSet::new())
        .unwrap();
    let consumers = request
        .targets
        .iter()
        .map(|target| target.identity().unwrap())
        .collect::<BTreeSet<_>>();
    let mut plan = DemandPlan {
        active_targets: consumers.clone(),
        ..Default::default()
    };
    let request_identity = RequestIdentity::new(&request).unwrap();
    let identity =
        ReportIdentity::new(&request_identity, &dag, &plan, &report, &consumers).unwrap();
    let mut receipts = BTreeMap::new();
    for target in &request.targets {
        let consumer = target.identity().unwrap();
        assert_eq!(identity.target(&consumer), Some(target));
        assert_eq!(
            identity.result(&consumer).unwrap().status,
            TargetStatus::Verified
        );
        let activities = identity.activities(&consumer).collect::<Vec<_>>();
        assert_eq!(activities.len(), 2);
        for activity in activities {
            assert_eq!(activity.record.target_id, consumer);
            assert_eq!(
                identity.subject(&activity.record.work_key).unwrap(),
                consumer
            );
            receipts.insert(
                activity.record.output_receipt.as_ref().unwrap().clone(),
                consumer.clone(),
            );
        }
        assert!(!identity.incomplete(&consumer));
    }
    assert_eq!(report.activities.len(), 4);
    assert_eq!(receipts.values().collect::<BTreeSet<_>>().len(), 2);
    drop(identity);
    let cancelled = consumers.first().unwrap().clone();
    plan.cancelled_targets.insert(cancelled.clone());
    let identity =
        ReportIdentity::new(&request_identity, &dag, &plan, &report, &consumers).unwrap();
    assert_eq!(identity.activities(&cancelled).count(), 0);
    let active = consumers
        .iter()
        .find(|consumer| **consumer != cancelled)
        .unwrap();
    assert_eq!(identity.activities(active).count(), 2);
}
