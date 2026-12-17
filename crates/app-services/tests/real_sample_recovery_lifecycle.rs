use app_services::cases as case_service;
use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::RunKey,
    structure_query::{RetryRunRequest, RunScope},
};
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::task_runtime::TaskManager;
use std::{fs::OpenOptions, path::PathBuf, sync::Arc, time::Duration};
use structure_runtime::runs::StructureRunControlService;

#[path = "support/real_sample_case_lifecycle.rs"]
mod case_lifecycle;
#[path = "support/real_sample_completion.rs"]
mod completion;
#[path = "support/real_sample_query_checks.rs"]
mod query_checks;

#[test]
#[ignore = "requires explicit FORENSICS_LIFECYCLE_CASE_ROOT, FORENSICS_LIFECYCLE_RUN_ID and FORENSICS_PERF_OUTPUT"]
fn retained_real_import_recovery_completes_case_lifecycle() {
    let root = PathBuf::from(std::env::var_os("FORENSICS_LIFECYCLE_CASE_ROOT").unwrap())
        .canonicalize()
        .unwrap();
    let configured = PathBuf::from(std::env::var_os("FORENSICS_PERF_OUTPUT").unwrap())
        .canonicalize()
        .unwrap();
    assert!(root.starts_with(&configured));
    let run_id = std::env::var("FORENSICS_LIFECYCLE_RUN_ID").unwrap();
    let active = case_service::open_case(&root).unwrap();
    let key = RunKey {
        case_id: active.meta.id.0.clone(),
        run_id: run_id.clone(),
    };
    let prior = {
        let connection = active.write_session().unwrap();
        StructureRunRepo::new(&*connection)
            .get(&key)
            .unwrap()
            .unwrap()
    };
    assert!(prior.state.allows_retry());
    let job = prior.registration.job_id.as_ref().unwrap();
    let tasks = Arc::new(TaskManager::new());
    let service = StructureRunControlService::new(
        tasks.clone(),
        Arc::new(StructureRunCapabilityPort::ordinary()),
    );
    let reference = service
        .retry(
            &active,
            &RetryRunRequest {
                regenerate_attempt_id: None,
                case_id: key.case_id.clone(),
                run_id,
                scope: RunScope::Run,
                client_request_key: uuid::Uuid::new_v4().to_string(),
            },
        )
        .unwrap();
    let result = loop {
        if let Some(result) = tasks.wait_task(job, Duration::from_secs(30)) {
            break result;
        }
        assert!(tasks.is_running(job), "run worker exited without a result");
    };
    let connection = active.write_session().unwrap();
    let current = StructureRunRepo::new(&*connection)
        .get(&key)
        .unwrap()
        .unwrap();
    let report = serde_json::json!({
        "priorState":prior.state, "priorAttempt":prior.registration.owner.attempt_id,
        "reference":reference, "state":current.state, "workerResult":result,
        "jobId":job, "caseId":key.case_id, "runId":key.run_id,
    });
    let output = root.parent().unwrap().parent().unwrap().join(format!(
        "recovery-{}.json",
        current.registration.owner.attempt_id
    ));
    serde_json::to_writer_pretty(
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(output)
            .unwrap(),
        &report,
    )
    .unwrap();
    result.unwrap();
    let completion = completion::require_confirmed_completion(&*connection, &root, &current);
    assert_eq!(current.registration.job_id, prior.registration.job_id);
    assert_eq!(current.registration.request, prior.registration.request);
    let source = case_lifecycle::select_source(&*connection, &root, &active.meta.id);
    let original = query_checks::run(&*connection, &root, &active.meta.id, &source);
    assert_eq!(original["allRequiredPassed"], true);
    drop(connection);
    let output = root.parent().unwrap().parent().unwrap();
    let mut lifecycle = case_lifecycle::run(active, &source, output, &original);
    lifecycle["completion"] = completion;
    serde_json::to_writer_pretty(
        OpenOptions::new()
            .create_new(true)
            .write(true)
            .open(output.join("lifecycle.json"))
            .unwrap(),
        &lifecycle,
    )
    .unwrap();
}
