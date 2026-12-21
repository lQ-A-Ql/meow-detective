use super::*;
use import_core::pipeline::JobChange;

#[test]
fn generic_cancel_of_an_unstarted_source_run_updates_its_capability_once() {
    use domain::structure_query::{CancelRunRequest, RunScope};
    use structure_runtime::runs::StructureRunControlService;

    let fixture = import_directory();
    let events = Arc::new(ProgressEvents::default());
    let mut runtime = runtime();
    runtime.events = Some(events.clone());
    let prepared = prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    let owner = &prepared.registration.owner;
    let job = domain::JobId(prepared.registration.job_id.clone().unwrap());
    assert_eq!(prepared.state, RunState::Queued);
    assert!(!runtime.tasks.is_running(&job.0));
    runtime.capabilities = Arc::new(runtime.capabilities.with_application_events(events.clone()));
    let controls =
        StructureRunControlService::new(runtime.tasks.clone(), runtime.capabilities.clone());
    let previous = state(&fixture, CapabilityKindDto::Artifacts);
    assert_eq!(previous, CapabilityStateDto::Ready);
    let request = CancelRunRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        scope: RunScope::Run,
    };
    for _ in 0..2 {
        runtime
            .cancel_structure_run(&controls, &fixture.case, &request)
            .unwrap();
    }

    let cancelled = processing_run(
        &fixture,
        post_import_service::ExecutableCapability::Artifacts,
    );
    assert_eq!(&cancelled.registration.owner, owner);
    assert_eq!(cancelled.state, RunState::Cancelled);
    assert_eq!(state(&fixture, CapabilityKindDto::Artifacts), previous);
    let conn = fixture.case.write_session().unwrap();
    let settled_job = JobRepo::new(&*conn).find_by_id(&job).unwrap().unwrap();
    assert_eq!(settled_job.status, "cancelled");
    let records = events.0.lock().unwrap();
    let observed: Vec<_> = records.iter().filter(|event| matches!(event,
        ApplicationEvent::CapabilityStatusChanged {
            data_source_id, attempt_id, state, ..
        } if data_source_id == &fixture.source.0 && attempt_id == &owner.attempt_id && *state == previous
    )).collect();
    assert_eq!(observed.len(), 1);
    assert_eq!(
        records
            .iter()
            .filter(|event| matches!(event,
                ApplicationEvent::Job { job_id, change: JobChange::Cancelled(_), .. }
                    if job_id == &job.0
            ))
            .count(),
        1
    );
}

#[test]
fn cancelling_a_source_queued_run_publishes_the_bound_attempt_and_terminal_job() {
    let fixture = import_directory();
    let events = Arc::new(ProgressEvents::default());
    let mut runtime = runtime();
    runtime.events = Some(events.clone());
    let prepared = prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    let (entered, observed) = mpsc::sync_channel(0);
    let (release, waiting) = mpsc::sync_channel(0);
    let root = fixture.case.case_root.clone();
    let source = fixture.source.clone();
    runtime
        .tasks
        .spawn_scoped_parallel(
            "source-catalog-reader".into(),
            TaskScope::data_source(&fixture.case.meta.id.0, &source.0, "source-catalog-reader"),
            TaskPriority::Interactive,
            Arc::new(AtomicBool::new(false)),
            move || {
                let connection =
                    persistence_source::SourceWriteSession::open_or_create(&root, &source)
                        .map_err(|error| error.to_string())?;
                persistence_source::test_fixtures::graph_node_count(&connection)
                    .map_err(|error| error.to_string())?;
                entered.send(()).unwrap();
                waiting.recv().unwrap();
                Ok(())
            },
        )
        .unwrap();
    observed.recv_timeout(Duration::from_secs(2)).unwrap();
    assert_eq!(
        post_import_service::enqueue_case_pending(
            &runtime,
            &mut app_services::cases::CaseWriteSession::open_existing(
                &(&fixture.case.case_root).join("app.db")
            )
            .unwrap(),
            &fixture.case.meta.id,
            &fixture.case.case_root,
        )
        .unwrap(),
        1
    );
    let queued = processing_run(
        &fixture,
        post_import_service::ExecutableCapability::Artifacts,
    );
    assert_eq!(queued.registration.owner, prepared.registration.owner);
    assert_eq!(queued.state, RunState::Queued);
    let job = domain::JobId(queued.registration.job_id.clone().unwrap());
    assert!(runtime.tasks.is_running(&job.0));
    assert!(post_import_service::cancel_capability(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &(&fixture.case.case_root).join("app.db")
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
        &fixture.source.0,
        post_import_service::ExecutableCapability::Artifacts,
    )
    .unwrap());
    let cancelled = processing_run(
        &fixture,
        post_import_service::ExecutableCapability::Artifacts,
    );
    assert_eq!(cancelled.registration.owner, queued.registration.owner);
    assert_eq!(cancelled.state, RunState::Cancelled);
    assert!(!runtime.tasks.is_running(&job.0));
    let connection = fixture.case.write_session().unwrap();
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert!(StructureRunRepo::new(&*connection)
        .list_activities(
            &queued.registration.owner.key,
            &queued.registration.owner.attempt_id,
            RunPageRequest::default(),
        )
        .unwrap()
        .entries
        .is_empty());
    let recorded = events.0.lock().unwrap();
    assert!(recorded.iter().any(|event| matches!(event,
        ApplicationEvent::CapabilityStatusChanged { attempt_id, .. }
            if attempt_id == &queued.registration.owner.attempt_id
    )));
    assert_eq!(
        recorded
            .iter()
            .filter(|event| matches!(event,
                ApplicationEvent::Job { job_id, change: JobChange::Cancelled(_), .. }
                    if job_id == &job.0
            ))
            .count(),
        1
    );
    assert!(!recorded.iter().any(|event| matches!(event,
        ApplicationEvent::Job { job_id, change: JobChange::Started(_), .. }
            if job_id == &job.0
    )));
    drop(recorded);
    release.send(()).unwrap();
    for (_, result) in runtime.tasks.wait_all(Duration::from_secs(20)) {
        result.unwrap();
    }
}

#[test]
fn rejected_source_registration_publishes_failure_for_the_original_attempt() {
    let fixture = import_directory();
    let events = Arc::new(ProgressEvents::default());
    let mut runtime = runtime();
    runtime.events = Some(events.clone());
    let prepared = prepare_processing(
        &fixture,
        structure_runtime::intake::NativeProcessingSelection::Artifacts,
    );
    runtime
        .tasks
        .retire_case_and_drain(&fixture.case.meta.id.0, Duration::from_secs(1));
    assert!(post_import_service::enqueue_case_pending(
        &runtime,
        &mut app_services::cases::CaseWriteSession::open_existing(
            &(&fixture.case.case_root).join("app.db")
        )
        .unwrap(),
        &fixture.case.meta.id,
        &fixture.case.case_root,
    )
    .is_err());
    let interrupted = processing_run(
        &fixture,
        post_import_service::ExecutableCapability::Artifacts,
    );
    assert_eq!(interrupted.registration.owner, prepared.registration.owner);
    assert_eq!(interrupted.state, RunState::Interrupted);
    let job = domain::JobId(interrupted.registration.job_id.clone().unwrap());
    let connection = fixture.case.write_session().unwrap();
    assert_eq!(
        JobRepo::new(&*connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap()
            .status,
        "failed"
    );
    assert_eq!(
        runtime.tasks.task_count_for_case(&fixture.case.meta.id.0),
        0
    );
    let recorded = events.0.lock().unwrap();
    assert!(recorded.iter().any(|event| matches!(event,
        ApplicationEvent::CapabilityStatusChanged { attempt_id, .. }
            if attempt_id == &prepared.registration.owner.attempt_id
    )));
    assert!(recorded.iter().any(|event| matches!(event,
        ApplicationEvent::Job { job_id, change: JobChange::Failed(_), .. }
            if job_id == &job.0
    )));
}
