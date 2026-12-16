use domain::structure::{RunState, StructureSubmission, TargetFailure, TargetStatus};
use persistence_sqlite::{repositories::RunRepoError, test_fixtures as storage};

use super::{execute_report, Fixture};
use crate::structure_run_service::{completion::commit_report, StructureRunServiceError};

fn failed_report(
    fixture: &mut Fixture,
) -> (
    domain::structure::RunOwner,
    StructureSubmission,
    crate::structure_runtime::RuntimeReport,
) {
    let capture = fixture.source(
        "no-output",
        b"registered bytes fail their resource admission",
    );
    let mut request = fixture.request(vec![capture]);
    request.resource_policy.active_work_items = 1;
    request.resource_policy.bytes = 1024 * 1024;
    request.resource_policy.page_bytes = 64 * 1024;
    let (owner, report) = execute_report(fixture, &request, "failure-accounting");
    assert!(report.publication_guards.is_empty());
    assert!(report
        .target_results
        .iter()
        .all(|result| { result.status == TargetStatus::Failed && result.evidence_ids.is_empty() }));
    (
        owner,
        StructureSubmission::from_registered(&request).unwrap(),
        report,
    )
}

#[test]
fn successful_report_without_guards_is_rejected_without_any_accounting_writes() {
    let mut fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("unguarded", b"actual successful read")]);
    let (owner, mut report) = execute_report(&mut fixture, &request, "unguarded-success");
    assert!(report
        .target_results
        .iter()
        .any(|result| result.status == TargetStatus::Verified));
    report.publication_guards.clear();
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    assert!(matches!(
        commit_report(
            &mut fixture.connection,
            &owner,
            &StructureSubmission::from_registered(&request).unwrap(),
            &report,
            false,
        ),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
}

#[test]
fn failure_report_without_guards_rejects_evidence_ids_and_positive_coverage() {
    let mut fixture = Fixture::new();
    let (owner, submission, mut report) = failed_report(&mut fixture);
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    report.target_results[0]
        .evidence_ids
        .insert("unfenced-evidence".into());
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    report.target_results[0].evidence_ids.clear();
    let domain::structure::TargetCoverage::Bytes(coverage) = &mut report.target_results[0].coverage
    else {
        panic!("actual RAW failure coverage");
    };
    coverage.verified = coverage.requested.clone();
    coverage.unknown.clear();
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
}

#[test]
fn failure_report_without_guards_rejects_goal_evidence_and_partial_status() {
    let mut fixture = Fixture::new();
    let (owner, submission, mut report) = failed_report(&mut fixture);
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    report.goal_results[0]
        .evidence_ids
        .insert("unfenced-evidence".into());
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    report.goal_results[0].evidence_ids.clear();
    report.goal_results[0].status = TargetStatus::Partial;
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
}

#[test]
fn failure_completion_rolls_back_targets_and_events_when_goal_accounting_fails() {
    let mut fixture = Fixture::new();
    let (owner, submission, report) = failed_report(&mut fixture);
    storage::set_confirmation_interrupted(&fixture.connection, true).unwrap();
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::Storage(_))
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
    assert!(!fixture.connection.in_transaction());
    storage::set_confirmation_interrupted(&fixture.connection, false).unwrap();
    assert_eq!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false).unwrap(),
        RunState::Failed
    );
}

#[test]
fn stale_owner_cannot_finalize_a_report_without_guards() {
    let mut fixture = Fixture::new();
    let (mut owner, submission, report) = failed_report(&mut fixture);
    owner.owner_id = "stale-owner".into();
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::Storage(RunRepoError::LostOwner))
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
}

#[test]
fn omitted_successful_activities_and_products_cannot_enter_failure_completion() {
    let mut fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("hidden-success", b"actually verified bytes")
    ]);
    let (owner, mut report) = execute_report(&mut fixture, &request, "hidden-success");
    report.publication_guards.clear();
    report.activities.clear();
    report.activity_stages.clear();
    for target in &mut report.target_results {
        target.status = TargetStatus::Failed;
        target.error = Some(TargetFailure::IoUnavailable);
        target.evidence_ids.clear();
        let domain::structure::TargetCoverage::Bytes(coverage) = &mut target.coverage else {
            panic!("actual RAW coverage");
        };
        coverage.verified.clear();
        coverage.unknown = coverage.requested.clone();
    }
    for goal in &mut report.goal_results {
        goal.status = TargetStatus::Failed;
        goal.error = Some(domain::structure::StructureGoalFailure::Target {
            failure: TargetFailure::IoUnavailable,
        });
        goal.evidence_ids.clear();
    }
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    assert!(!report.read_plans.is_empty());
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    report.read_plans.clear();
    assert!(matches!(
        commit_report(&mut fixture.connection, &owner, &submission, &report, false),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
}

#[test]
fn revoked_retired_ranges_finalize_failure_without_changing_their_historical_receipts() {
    let mut fixture = Fixture::new();
    let capture = fixture.source("retired-unavailable", b"actual retired RAW evidence");
    let view =
        domain::structure::canonical_identity("registered-source-view-v1", &capture).unwrap();
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = [domain::structure::StructureGoal::RangeRead].into();
    request.resource_policy.active_work_items = 1;
    request.resource_policy.page_rows = 1;
    request.targets = (0..8)
        .map(|offset| domain::structure::TargetSelector::Block {
            view_id: view.clone(),
            range: domain::structure::ByteRange::new(offset, 1).unwrap(),
        })
        .collect();
    let source = capture.source;
    storage::after_retired_target(&fixture.connection, &view, move || {
        source_kernel::source_runtime::invalidate_source(&source.case_id, &source.source_id);
    })
    .unwrap();
    let (owner, report) = execute_report(&mut fixture, &request, "retired-unavailable");
    assert!(report.publication_guards.is_empty());
    assert!(!report.unavailable_activities.is_empty());
    assert!(report
        .target_results
        .iter()
        .all(|target| target.evidence_ids.is_empty()
            && !target.coverage.has_proven_portion().unwrap()));
    let receipts = storage::saved_receipt_bodies(&fixture.connection).unwrap();
    assert!(!receipts.is_empty());
    assert_eq!(
        commit_report(
            &mut fixture.connection,
            &owner,
            &StructureSubmission::from_registered(&request).unwrap(),
            &report,
            false
        )
        .unwrap(),
        RunState::Failed,
    );
    assert_eq!(
        storage::saved_receipt_bodies(&fixture.connection).unwrap(),
        receipts
    );
    let repository = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Failed
    );
    let historical = repository
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest::default(),
        )
        .unwrap();
    assert!(historical.entries.iter().any(|entry| {
        let activity = &entry.registration.activity;
        activity.state == domain::structure::ActivityState::Succeeded
            && activity.output_receipt.is_some()
            && repository
                .activity_unavailability(&owner.key, &owner.attempt_id, &activity.work_key)
                .unwrap()
                .is_some()
    }));
}

#[test]
fn guard_removal_cannot_hide_archived_success_from_failure_accounting() {
    let mut fixture = Fixture::new();
    let mut request = fixture.request(vec![
        fixture.source("archived-success", b"actual archived proof")
    ]);
    request.resource_policy.active_work_items = 1;
    request.resource_policy.page_rows = 1;
    let (owner, mut report) = execute_report(&mut fixture, &request, "archived-success");
    let repository = persistence_sqlite::repositories::StructureRunRepo::new(&fixture.connection);
    let archived = repository
        .list_window_outputs(
            &owner.key,
            &owner.attempt_id,
            persistence_sqlite::repositories::RunPageRequest::default(),
        )
        .unwrap();
    assert!(!archived.entries.is_empty());
    assert!(!report.publication_guards.is_empty());
    report.publication_guards.clear();
    report.activities.clear();
    report.analysis_results.clear();
    report.native_results.clear();
    report.read_plans.clear();
    for target in &mut report.target_results {
        target.status = TargetStatus::Failed;
        target.error = Some(TargetFailure::IoUnavailable);
        target.evidence_ids.clear();
        let domain::structure::TargetCoverage::Bytes(coverage) = &mut target.coverage else {
            panic!("actual RAW coverage");
        };
        coverage.verified.clear();
        coverage.unknown = coverage.requested.clone();
    }
    for goal in &mut report.goal_results {
        goal.status = TargetStatus::Failed;
        goal.error = Some(domain::structure::StructureGoalFailure::Target {
            failure: TargetFailure::IoUnavailable,
        });
        goal.evidence_ids.clear();
    }
    let before = storage::runtime_rows(&fixture.connection).unwrap();
    assert!(matches!(
        commit_report(
            &mut fixture.connection,
            &owner,
            &StructureSubmission::from_registered(&request).unwrap(),
            &report,
            false
        ),
        Err(StructureRunServiceError::InvalidRequest)
    ));
    assert_eq!(storage::runtime_rows(&fixture.connection).unwrap(), before);
}
