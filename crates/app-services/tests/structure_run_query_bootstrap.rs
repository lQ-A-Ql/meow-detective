#[path = "structure_run_query_bootstrap/failures.rs"]
mod failures;
#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod runtime_fixture;
#[path = "structure_run_query_bootstrap/schema.rs"]
mod schema;
#[path = "structure_run_query_bootstrap/snapshot.rs"]
mod snapshot;

use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::ActivityState;
use domain::structure_query::{ActivityPlan, RunInput, RunInputRequest, RunPageRequest};
use domain::{
    structure::{
        AcquisitionId, ConflictReason, RunOwner, RunState, StructureBootstrapResult,
        StructureBootstrapSourceKind, StructureInputRef, StructureIntakeRef, StructureSubmission,
        TargetFailure,
    },
    DataSourceId,
};
use persistence_sqlite::{
    open_existing_case_read_only,
    repositories::{
        case_repo::CaseRepo, datasource_repo::DataSourceRepo,
        structure_run_input_repo::StructureRunInputRepo, structure_run_repo::StructureRunRepo,
    },
};
use source_kernel::active_case::ActiveCase;
use structure_runtime::structure_intake_service::{
    prepare_structure_intake, PrepareStructureIntake,
};
use structure_runtime::{
    structure_run_query_service::{StructureRunQueryError, StructureRunQueryService},
    structure_run_service::{execute_structure_run, submit_structure_run, StructureRunExecution},
};

use runtime_fixture::Fixture;

const RAW_BYTES: &[u8] = b"independent bootstrap query raw content oracle";

fn submission(fixture: &Fixture, labels: &[&str]) -> StructureSubmission {
    let mut options = fixture.request(vec![]);
    options.resource_policy.cpu = 1;
    options.resource_policy.readers = 1;
    StructureSubmission {
        case_id: fixture.case_id.0.clone(),
        inputs: labels
            .iter()
            .map(|label| StructureInputRef::Intake {
                intake: StructureIntakeRef {
                    case_id: fixture.case_id.0.clone(),
                    ticket_id: format!("ticket-{label}"),
                    source_id: format!("source-{label}"),
                    acquisition_id: AcquisitionId::new(format!("capture-{label}")).unwrap(),
                },
            })
            .collect(),
        targets: vec![],
        version_selection: options.version_selection,
        goals: options.goals,
        analysis_profiles: BTreeSet::new(),
        resource_policy: options.resource_policy,
        adapter_hints: BTreeSet::new(),
        import_options: None,
    }
}

fn prepare(fixture: &Fixture, submission: &StructureSubmission) -> Vec<PathBuf> {
    submission
        .inputs
        .iter()
        .filter_map(|input| match input {
            StructureInputRef::Intake { intake } => Some(intake),
            StructureInputRef::Registered { .. } => None,
        })
        .map(|input| {
            let path = fixture.root.path().join(format!("{}.raw", input.source_id));
            std::fs::write(&path, RAW_BYTES).unwrap();
            prepare_structure_intake(PrepareStructureIntake {
                connection: &fixture.connection,
                active_case_id: &fixture.case_id,
                submission,
                input,
                source_kind: StructureBootstrapSourceKind::RawFile,
                source_path: &path,
            })
            .unwrap();
            path
        })
        .collect()
}

fn run(fixture: &Fixture, submission: &StructureSubmission, client: &str) -> (RunOwner, RunState) {
    let owner = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        submission,
        client,
        None,
    )
    .unwrap()
    .run
    .registration
    .owner;
    let state = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    (owner, state)
}

fn active(fixture: &Fixture) -> ActiveCase {
    ActiveCase::new(
        CaseRepo::new(&fixture.connection)
            .find_by_id(&fixture.case_id)
            .unwrap()
            .unwrap(),
        fixture.root.path().to_owned(),
        open_existing_case_read_only(&fixture.root.path().join("app.db")).unwrap(),
    )
}

fn input_request(owner: &RunOwner, ticket: &str) -> RunInputRequest {
    RunInputRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        ticket_id: ticket.into(),
    }
}

fn activity_request(owner: &RunOwner) -> RunPageRequest {
    RunPageRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        cursor: None,
        limit: 64,
        page_bytes: 1024 * 1024,
    }
}

fn persisted_result(value: &RunInput) -> StructureBootstrapResult {
    value.result.clone()
}

#[test]
fn actual_bootstrap_and_registered_activities_share_query_with_native_input_results() {
    let fixture = Fixture::new();
    let mut submission = submission(&fixture, &["new"]);
    submission.inputs.push(StructureInputRef::Registered {
        capture: fixture.source("registered-query", b"existing registered byte oracle"),
    });
    let paths = prepare(&fixture, &submission);
    let (owner, state) = run(&fixture, &submission, "mixed-query");
    assert_eq!(state, RunState::Succeeded);
    let service = StructureRunQueryService::new();
    let active = active(&fixture);
    let input = service
        .get_input(&active, &input_request(&owner, "ticket-new"))
        .unwrap();
    let stored = StructureRunInputRepo::new(&fixture.connection)
        .find(&owner, "ticket-new")
        .unwrap()
        .unwrap();
    assert_eq!(input.result, stored.result);
    assert_eq!(input.definition, stored.definition);
    let definition = &input.definition;
    assert_eq!(definition.key().unwrap(), input.work_key);
    assert_eq!(definition.input_subject_id, input.input_subject_id);
    let StructureBootstrapResult::Observed { receipt } = persisted_result(&input) else {
        panic!("actual RAW bootstrap must preserve its observation");
    };
    receipt.validate().unwrap();
    assert_eq!(receipt.content.logical_size, RAW_BYTES.len() as u64);
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
    let page = service
        .list_activities(
            &active,
            &activity_request(&owner),
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    assert_eq!(page.entries.len(), 5);
    let bootstrap = page
        .entries
        .iter()
        .find(|entry| entry.work_key == input.work_key)
        .unwrap();
    assert_eq!(bootstrap.state, ActivityState::Succeeded);
    assert_eq!(bootstrap.target_id, input.input_subject_id);
    assert_eq!(
        bootstrap.plan,
        ActivityPlan::Bootstrap(Box::new(input.definition.clone()))
    );
    assert_eq!(bootstrap.result, Some(input.result.clone()));
    assert_eq!(
        bootstrap.output_receipt.as_deref(),
        Some(receipt.id.as_str())
    );
    assert!(bootstrap.error.is_none());
    let native_count = page
        .entries
        .iter()
        .filter(|entry| matches!(entry.plan, ActivityPlan::Standard(_)))
        .count();
    assert_eq!(native_count, 4);
    let receipts =
        persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo::new(
            &fixture.connection,
        );
    let mut verified_new_input = 0;
    for entry in &page.entries {
        if !matches!(entry.plan, ActivityPlan::Standard(_)) {
            continue;
        }
        let stored = receipts
            .get_for_run(&owner, entry.output_receipt.as_deref().unwrap())
            .unwrap()
            .unwrap();
        let persistence_sqlite::repositories::structure_receipt_repo::StoredStructureReceipt::Range(
            verified,
        ) = stored
        else {
            panic!("registered RAW activities must retain their read receipts");
        };
        if verified.source_revision == receipt.capture.source {
            assert_eq!(
                verified.output_sha256,
                infrastructure::hashing::sha256_bytes(RAW_BYTES)
            );
            verified_new_input += 1;
        }
    }
    assert_eq!(verified_new_input, 2);
    for text in [
        format!("{:?}", input.definition),
        format!("{:?}", input.result),
        format!("{page:?}"),
    ] {
        assert!(!text.contains("sourcePath"));
        assert!(!text.contains("locator"));
        assert!(!text.contains(paths[0].to_str().unwrap()));
    }
}

#[test]
fn unavailable_raw_input_exposes_the_actual_failed_result_and_activity_reason() {
    let fixture = Fixture::new();
    let submission = submission(&fixture, &["missing", "readable"]);
    let paths = prepare(&fixture, &submission);
    std::fs::remove_file(&paths[0]).unwrap();
    let (owner, state) = run(&fixture, &submission, "unavailable-query");
    assert_eq!(state, RunState::Partial);
    let service = StructureRunQueryService::new();
    let active = active(&fixture);
    let failed = service
        .get_input(&active, &input_request(&owner, "ticket-missing"))
        .unwrap();
    let StructureBootstrapResult::Failed { failure, .. } = persisted_result(&failed) else {
        panic!("missing RAW input must persist its failure");
    };
    assert_eq!(failure, TargetFailure::IoUnavailable);
    let page = service
        .list_activities(
            &active,
            &activity_request(&owner),
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    let activity = page
        .entries
        .iter()
        .find(|entry| entry.work_key == failed.work_key)
        .unwrap();
    assert_eq!(activity.state, ActivityState::Failed);
    assert_eq!(activity.error, Some(failure));
    assert_eq!(activity.result, Some(failed.result.clone()));
    assert!(activity.output_receipt.is_none());
    let readable = service
        .get_input(&active, &input_request(&owner, "ticket-readable"))
        .unwrap();
    assert!(matches!(
        persisted_result(&readable),
        StructureBootstrapResult::Observed { .. }
    ));
    let stats = StructureRunInputRepo::new(&fixture.connection)
        .current_attempt_statistics(&owner)
        .unwrap();
    assert_eq!(
        (stats.frozen, stats.observed, stats.failed, stats.unrecorded),
        (0, 1, 1, 0)
    );
}

#[test]
fn changed_authorized_raw_input_reports_native_input_changed_failure() {
    let fixture = Fixture::new();
    let submission = submission(&fixture, &["changed"]);
    let paths = prepare(&fixture, &submission);
    std::fs::write(&paths[0], b"replaced").unwrap();
    let (owner, state) = run(&fixture, &submission, "changed-query");
    assert_eq!(state, RunState::Failed);
    let service = StructureRunQueryService::new();
    let active = active(&fixture);
    let input = service
        .get_input(&active, &input_request(&owner, "ticket-changed"))
        .unwrap();
    let expected = TargetFailure::Conflicted {
        reason: ConflictReason::InputChanged,
    };
    let StructureBootstrapResult::Failed { failure, .. } = persisted_result(&input) else {
        panic!("changed RAW must persist its native failure");
    };
    assert_eq!(failure, expected);
    let activities = service
        .list_activities(
            &active,
            &activity_request(&owner),
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    assert_eq!(activities.entries.len(), 1);
    assert_eq!(activities.entries[0].error, Some(expected));
}

#[test]
fn historical_input_survives_source_deletion_and_uses_the_requested_attempt() {
    let fixture = Fixture::new();
    let submission = submission(&fixture, &["retained", "unavailable"]);
    let paths = prepare(&fixture, &submission);
    std::fs::remove_file(&paths[1]).unwrap();
    let (owner, state) = run(&fixture, &submission, "history-query");
    assert_eq!(state, RunState::Partial);
    let service = StructureRunQueryService::new();
    let active = active(&fixture);
    let request = input_request(&owner, "ticket-retained");
    let first = service.get_input(&active, &request).unwrap();
    DataSourceRepo::new(&fixture.connection)
        .delete_cascade_with_audit(&DataSourceId("source-retained".into()), "{}")
        .unwrap();
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId("source-retained".into()))
        .unwrap()
        .is_none());
    let next = RunOwner {
        key: owner.key.clone(),
        attempt_id: "historical-input-attempt".into(),
        owner_id: "historical-input-owner".into(),
    };
    StructureRunRepo::new(&fixture.connection)
        .retry(&owner, RunState::Partial, &next)
        .unwrap();
    assert_eq!(service.get_input(&active, &request).unwrap(), first);
    assert!(matches!(
        service.get_input(&active, &input_request(&next, "ticket-retained")),
        Err(StructureRunQueryError::Unavailable)
    ));
}

#[test]
fn input_query_is_readonly_and_rejects_foreign_run_attempt_ticket_and_case() {
    let fixture = Fixture::new();
    let first = submission(&fixture, &["first"]);
    prepare(&fixture, &first);
    let (first_owner, _) = run(&fixture, &first, "first-query");
    let second = submission(&fixture, &["second"]);
    prepare(&fixture, &second);
    let (second_owner, _) = run(&fixture, &second, "second-query");
    let service = StructureRunQueryService::new();
    let active = active(&fixture);
    let before: u64 = active
        .connection()
        .unwrap()
        .query_row("SELECT total_changes()", [], |row| row.get(0))
        .unwrap();
    service
        .get_input(&active, &input_request(&first_owner, "ticket-first"))
        .unwrap();
    for request in [
        input_request(&first_owner, "ticket-second"),
        input_request(&second_owner, "ticket-first"),
        RunInputRequest {
            attempt_id: second_owner.attempt_id,
            ..input_request(&first_owner, "ticket-first")
        },
    ] {
        assert!(matches!(
            service.get_input(&active, &request),
            Err(StructureRunQueryError::Unavailable)
        ));
    }
    let mut meta = active.meta.clone();
    meta.id = domain::CaseId("foreign-input-case".into());
    CaseRepo::new(&fixture.connection).create(&meta).unwrap();
    let foreign = ActiveCase::new(
        meta,
        fixture.root.path().to_owned(),
        open_existing_case_read_only(&fixture.root.path().join("app.db")).unwrap(),
    );
    assert!(matches!(
        service.get_input(&foreign, &input_request(&first_owner, "ticket-first")),
        Err(StructureRunQueryError::Unavailable)
    ));
    let after: u64 = active
        .connection()
        .unwrap()
        .query_row("SELECT total_changes()", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, before);
}
