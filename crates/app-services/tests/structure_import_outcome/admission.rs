use super::fixture;

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{RunOwner, RunState};
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use std::sync::{atomic::AtomicBool, Arc};
use structure_runtime::{
    structure_run_control_service::{execute_and_publish, StructureRunControlError},
    structure_run_service::StructureRunExecution,
};

#[test]
fn import_admission_timeout_publishes_an_interrupted_job_and_allows_actual_retry() {
    let mut fixture = fixture::Fixture::directory(false);
    let cancel = Arc::new(AtomicBool::new(false));
    let occupied = import_core::import_group_gate::acquire_import_group_slot(
        &fixture.runtime.case_id.0,
        &cancel,
    )
    .unwrap();
    let capabilities = StructureRunCapabilityPort::ordinary();
    let execute = |fixture: &mut fixture::Fixture, owner| {
        execute_and_publish(
            StructureRunExecution {
                connection: &mut fixture.runtime.connection,
                case_root: fixture.runtime.root.path(),
                active_case_id: &fixture.runtime.case_id,
                owner,
                cancel: &cancel,
                capabilities: &capabilities,
            },
            None,
            || {},
        )
    };
    let started = std::time::Instant::now();
    let owner = fixture.owner.clone();
    assert!(matches!(
        execute(&mut fixture, &owner),
        Err(StructureRunControlError::ImportAdmissionTimeout)
    ));
    eprintln!("Admission timeout elapsed {:?}", started.elapsed());
    let runs = StructureRunRepo::new(&fixture.runtime.connection);
    assert_eq!(
        runs.get(&fixture.owner.key).unwrap().unwrap().state,
        RunState::Interrupted
    );
    assert_eq!(fixture.job().status, "failed");
    drop(occupied);

    let next = RunOwner {
        key: fixture.owner.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    StructureRunControlRepo::new(&fixture.runtime.connection)
        .retry(
            &fixture.owner,
            RunState::Interrupted,
            &next,
            &RunControlScope::Run,
            "retry-admission",
        )
        .unwrap();
    let state = execute(&mut fixture, &next).unwrap();
    let runs = StructureRunRepo::new(&fixture.runtime.connection);
    assert!(matches!(state, RunState::Succeeded | RunState::Partial));
    assert_eq!(fixture.job().status, "completed");
    assert!(runs.activity_counts(&next).unwrap().0 > 0);
    assert_eq!(
        runs.get_attempt(&fixture.owner.key, &fixture.owner.attempt_id)
            .unwrap()
            .unwrap()
            .state,
        RunState::Interrupted,
    );
    assert!(!runs
        .goal_results(&next.key, &next.attempt_id)
        .unwrap()
        .is_empty());
}
