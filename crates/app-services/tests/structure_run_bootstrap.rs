#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;
#[path = "../../structure-runtime/tests/support/structure_runtime_request.rs"]
mod runtime_request;

use std::sync::{atomic::AtomicBool, Arc};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    AcquisitionId, ActivityState, RunState, StructureBootstrapSourceKind, StructureInputRef,
    StructureIntakeRef, StructureSubmission, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;

use fixture::Fixture;

fn submission(fixture: &Fixture, count: usize) -> StructureSubmission {
    let options = fixture.request(vec![]);
    StructureSubmission {
        case_id: fixture.case_id.0.clone(),
        inputs: (0..count)
            .map(|index| StructureInputRef::Intake {
                intake: StructureIntakeRef {
                    case_id: fixture.case_id.0.clone(),
                    ticket_id: format!("ticket-{index}"),
                    source_id: format!("observed-source-{index}"),
                    acquisition_id: AcquisitionId::new(format!("acquisition-{index}")).unwrap(),
                },
            })
            .collect(),
        targets: vec![],
        version_selection: options.version_selection,
        goals: options.goals,
        analysis_profiles: options.analysis_profiles,
        resource_policy: options.resource_policy,
        adapter_hints: options.adapter_hints,
        import_options: None,
    }
}

fn prepare(
    fixture: &mut Fixture,
    submission: &StructureSubmission,
    index: usize,
    path: &std::path::Path,
    kind: StructureBootstrapSourceKind,
) {
    let StructureInputRef::Intake { intake } = &submission.inputs[index] else {
        panic!("input must be an authorized intake");
    };
    prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission,
        input: intake,
        source_kind: kind,
        source_path: path,
    })
    .unwrap();
}

#[test]
fn a_new_raw_input_is_observed_and_reads_through_one_persistent_run() {
    let mut fixture = Fixture::new();
    let mut submission = submission(&fixture, 1);
    submission.resource_policy.cpu = 1;
    submission.resource_policy.readers = 1;
    let path = fixture.root.path().join("new.raw");
    std::fs::write(&path, b"actual newly authorized input bytes").unwrap();
    prepare(
        &mut fixture,
        &submission,
        0,
        &path,
        StructureBootstrapSourceKind::RawFile,
    );
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "new-raw-run",
        None,
    )
    .unwrap();
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let input = StructureRunInputRepo::new(&fixture.connection)
        .find(owner, "ticket-0")
        .unwrap()
        .unwrap();
    let domain::structure::StructureBootstrapResult::Observed { receipt } = input.result else {
        panic!("actual RAW input did not preserve its observation");
    };
    receipt.validate().unwrap();
    assert_eq!(receipt.capture.source.revision, 1);
    assert_eq!(
        receipt.content.logical_size,
        b"actual newly authorized input bytes".len() as u64
    );
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
    let activities = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(activities.entries.len(), 3);
    assert!(activities
        .entries
        .iter()
        .all(|entry| entry.registration.activity.state == ActivityState::Succeeded));
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 1);
    let target = &targets.entries[0];
    assert_eq!(target.status, TargetStatus::Verified);
    let verified = persistence_sqlite::repositories::StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(owner, target.evidence_ids.first().unwrap())
        .unwrap()
        .unwrap();
    let persistence_sqlite::repositories::StoredStructureReceipt::Range(verified) = verified else {
        panic!("the actual RAW range must retain a read receipt");
    };
    assert_eq!(
        verified.output_sha256,
        infrastructure::hashing::sha256_bytes(b"actual newly authorized input bytes")
    );
}

#[test]
fn an_unavailable_new_input_preserves_the_independent_observation_and_content_target() {
    let mut fixture = Fixture::new();
    let submission = submission(&fixture, 2);
    let first = fixture.root.path().join("unavailable.raw");
    let second = fixture.root.path().join("independent.raw");
    std::fs::write(&first, b"unavailable input").unwrap();
    std::fs::write(&second, b"independent authorized input").unwrap();
    prepare(
        &mut fixture,
        &submission,
        0,
        &first,
        StructureBootstrapSourceKind::RawFile,
    );
    prepare(
        &mut fixture,
        &submission,
        1,
        &second,
        StructureBootstrapSourceKind::RawFile,
    );
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "independent-bootstrap",
        None,
    )
    .unwrap();
    std::fs::remove_file(first).unwrap();
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let statistics = StructureRunInputRepo::new(&fixture.connection)
        .current_attempt_statistics(owner)
        .unwrap();
    assert_eq!(
        (
            statistics.frozen,
            statistics.observed,
            statistics.failed,
            statistics.unrecorded
        ),
        (0, 1, 1, 0)
    );
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 1);
    assert_eq!(targets.entries[0].status, TargetStatus::Verified);
}

#[test]
fn all_input_failures_finish_the_run_without_creating_content_receipts() {
    let mut fixture = Fixture::new();
    let submission = submission(&fixture, 1);
    let path = fixture.root.path().join("failed.raw");
    std::fs::write(&path, b"failed input").unwrap();
    prepare(
        &mut fixture,
        &submission,
        0,
        &path,
        StructureBootstrapSourceKind::RawFile,
    );
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "failed-bootstrap",
        None,
    )
    .unwrap();
    std::fs::remove_file(path).unwrap();
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Failed
    );
    let count = persistence_sqlite::test_fixtures::receipt_count(&fixture.connection).unwrap();
    assert_eq!(count, 0);
    assert_eq!(
        StructureRunInputRepo::new(&fixture.connection)
            .current_attempt_statistics(owner)
            .unwrap()
            .failed,
        1
    );
}

#[test]
fn bootstrap_resource_and_deadline_failures_are_persisted_before_opening_source_storage() {
    use domain::structure::{ResourceKind, StructureBootstrapResult, TargetFailure};

    for deadline in [false, true] {
        let mut fixture = Fixture::new();
        let mut submission = submission(&fixture, 1);
        if deadline {
            submission.resource_policy.deadline_unix_ms = Some(1);
        } else {
            submission.resource_policy.bytes = 4096;
            submission.resource_policy.page_bytes = 1024;
        }
        let path = fixture.root.path().join("admission.raw");
        std::fs::write(&path, [0x62; 4096]).unwrap();
        prepare(
            &mut fixture,
            &submission,
            0,
            &path,
            StructureBootstrapSourceKind::RawFile,
        );
        let creation = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            "bootstrap-admission",
            None,
        )
        .unwrap();
        let owner = &creation.run.registration.owner;
        let cancel = Arc::new(AtomicBool::new(false));
        assert_eq!(
            execute_structure_run(StructureRunExecution {
                connection: &mut fixture.connection,
                case_root: fixture.root.path(),
                active_case_id: &fixture.case_id,
                owner,
                cancel: &cancel,
                capabilities: &StructureRunCapabilityPort::ordinary(),
            })
            .unwrap(),
            RunState::Failed
        );
        let input = StructureRunInputRepo::new(&fixture.connection)
            .find(owner, "ticket-0")
            .unwrap()
            .unwrap();
        let StructureBootstrapResult::Failed { failure, .. } = input.result else {
            panic!("admission must record the failure");
        };
        if deadline {
            assert_eq!(failure, TargetFailure::DeadlineExceeded);
        } else {
            assert!(matches!(
                failure,
                TargetFailure::ResourceLimit {
                    resource: ResourceKind::Bytes,
                    required,
                    limit: 4096,
                } if required > 4096
            ));
        }
        let activities = StructureRunRepo::new(&fixture.connection)
            .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap();
        assert_eq!(activities.entries.len(), 1);
        let activity = &activities.entries[0].registration.activity;
        assert_eq!(activity.state, ActivityState::Failed);
        assert_eq!(activity.failure.as_ref(), Some(&failure));
        assert!(activity.output_receipt.is_none());
        assert!(!cancel.load(std::sync::atomic::Ordering::Acquire));
        let source = domain::DataSourceId("observed-source-0".into());
        assert!(
            !persistence_source::control::source_db_path(fixture.root.path(), &source).exists()
        );
        assert!(!fixture.connection.in_transaction());
    }
}
