#![cfg(windows)]

pub(crate) mod fixture;

use std::time::Duration;

use analysis_core::registry_browser_service;
use app_services::tasks as evidence_tasks;
use domain::{
    evidence_task::{EvidenceTaskResult, EvidenceTaskState},
    registry_browser::RegistryHiveCloseRequest,
};
use persistence_sqlite::repositories::JobRepo;

use super::{cancel, launch};
use fixture::Fixture;

#[test]
fn registry_task_reads_the_live_hive_and_publishes_the_actual_search_result() {
    let fixture = Fixture::new();
    let session = fixture.open_session();
    let (active, plan) = fixture.plan(&session, "ProductName");
    let task = launch(
        fixture.state.clone(),
        fixture.app.handle().clone(),
        active,
        plan,
        fixture.connection(),
    )
    .unwrap();
    assert_eq!(
        fixture
            .state
            .task_manager()
            .wait_task(&task.task_id, Duration::from_secs(10)),
        Some(Ok(()))
    );
    let connection = fixture.connection();
    let stored = evidence_tasks::get(&connection, &fixture.case, &task.task_id).unwrap();
    assert_eq!(stored.state, EvidenceTaskState::Completed);
    let Some(EvidenceTaskResult::RegistrySearch(result)) = stored.result else {
        panic!("Registry task must publish its search result");
    };
    assert!(result.complete);
    assert!(result.total_matches > 0);
    assert!(result.hits.iter().any(|hit| hit.name == "ProductName"));
    assert_eq!(
        JobRepo::new(&connection)
            .find_by_id(&domain::JobId(task.task_id))
            .unwrap()
            .unwrap()
            .status,
        "completed"
    );
    assert!(fixture.state.try_case_transition().is_ok());
    assert_eq!(std::fs::read(&fixture.evidence).unwrap(), fixture.original);
}

#[test]
fn waiting_registry_task_retains_case_access_and_rejects_a_closed_hive_session() {
    let fixture = Fixture::new();
    let session = fixture.open_session();
    let (active, plan) = fixture.plan(&session, "ProductName");
    let launch_connection = fixture.connection();
    let mut connection = fixture.connection();
    let task = connection
        .with_immediate_tx(|writer| -> persistence_sqlite::DbResult<_> {
            let task = launch(
                fixture.state.clone(),
                fixture.app.handle().clone(),
                active,
                plan,
                launch_connection,
            )
            .unwrap();
            assert_eq!(
                evidence_tasks::get(writer, &fixture.case, &task.task_id)
                    .unwrap()
                    .state,
                EvidenceTaskState::Queued
            );
            assert!(fixture.state.try_case_transition().is_err());
            registry_browser_service::close_hive(
                fixture.state.registry_browser(),
                &fixture.case.0,
                RegistryHiveCloseRequest {
                    session_id: session,
                },
            )
            .unwrap();
            Ok(task)
        })
        .unwrap();
    assert_eq!(
        fixture
            .state
            .task_manager()
            .wait_task(&task.task_id, Duration::from_secs(10)),
        Some(Ok(()))
    );
    let stored = evidence_tasks::get(&connection, &fixture.case, &task.task_id).unwrap();
    assert_eq!(stored.state, EvidenceTaskState::Failed);
    assert_eq!(stored.error_code.as_deref(), Some("expiredSession"));
    assert!(stored.result.is_none());
    assert_eq!(
        JobRepo::new(&connection)
            .find_by_id(&domain::JobId(task.task_id))
            .unwrap()
            .unwrap()
            .status,
        "failed"
    );
    assert!(fixture.state.try_case_transition().is_ok());
    assert_eq!(std::fs::read(&fixture.evidence).unwrap(), fixture.original);
}

#[test]
fn cancelled_registry_task_finishes_cancelled_without_publishing_search_results() {
    let fixture = Fixture::new();
    let session = fixture.open_session();
    let (active, plan) = fixture.plan(&session, "ProductName");
    let task_id = plan.task.task_id.clone();
    let cancelling = cancel(&fixture.state, active.clone(), &task_id).unwrap();
    assert_eq!(cancelling.state, EvidenceTaskState::Cancelling);
    launch(
        fixture.state.clone(),
        fixture.app.handle().clone(),
        active,
        plan,
        fixture.connection(),
    )
    .unwrap();
    assert_eq!(
        fixture
            .state
            .task_manager()
            .wait_task(&task_id, Duration::from_secs(10)),
        Some(Ok(()))
    );
    let connection = fixture.connection();
    let stored = evidence_tasks::get(&connection, &fixture.case, &task_id).unwrap();
    assert_eq!(stored.state, EvidenceTaskState::Cancelled);
    assert_eq!(stored.error_code.as_deref(), Some("CANCELLED"));
    assert!(stored.result.is_none());
    assert_eq!(
        JobRepo::new(&connection)
            .find_by_id(&domain::JobId(task_id))
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert_eq!(
        fixture
            .state
            .registry_browser()
            .stats()
            .unwrap()
            .session_count,
        1
    );
    assert!(fixture.state.try_case_transition().is_ok());
    assert_eq!(std::fs::read(&fixture.evidence).unwrap(), fixture.original);
}
