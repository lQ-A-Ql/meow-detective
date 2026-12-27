use std::sync::Arc;
use std::time::Duration;

use app_services::import::{
    ImportAnalysisMode, ImportRequest, ImportService, ImportSettings, ImportSourceKind,
    StructureRunCapabilityPort,
};
use domain::structure::{ActivityState, RunState, StructureInputRef, StructureSubmission};
use domain::DataSourcePlatform;
use persistence_sqlite::repositories::{
    DataSourceRepo, JobRepo, RunEvent, RunPageRequest, StructureRunInputRepo, StructureRunRepo,
};
use source_kernel::task_runtime::TaskManager;

#[test]
fn six_linux_images_publish_independent_sources_and_replay_one_job() {
    check_set(6, None, false);
}

#[test]
fn single_worker_captures_only_one_image_at_a_time() {
    check_set(2, Some(1), false);
}

#[test]
fn missing_image_keeps_the_independent_member_and_its_receipt() {
    check_set(2, Some(2), true);
}

fn check_set(count: usize, workers: Option<usize>, remove_one: bool) {
    let directory = tempfile::tempdir().unwrap();
    let inputs = directory.path().join("inputs");
    std::fs::create_dir(&inputs).unwrap();
    for index in 0..count {
        let release = format!("ID=linux\nVERSION_ID={index}\n");
        let image = testing::builders::linux_root_ext4_image_os_release_files(
            release.as_bytes(),
            b"ID=linux\n",
        );
        std::fs::write(inputs.join(format!("host-{index}.raw")), image).unwrap();
    }
    let case =
        app_services::cases::create_case(&directory.path().join("cases"), "set", None).unwrap();
    let mut connection =
        persistence_sqlite::CaseWriteSession::open_existing(&case.db_path()).unwrap();
    let tasks = TaskManager::new();
    let request = ImportRequest {
        client_request_key: "independent-images".into(),
        source_path: inputs.to_str().unwrap().into(),
        source_kind: ImportSourceKind::LinuxEvidenceSet,
        platform: DataSourcePlatform::Linux,
        profile: None,
        settings: ImportSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_import_workers: workers,
            max_analysis_workers: None,
        },
    };
    let service = ImportService::new();
    if remove_one {
        service.submit(&case, request.clone()).unwrap();
        std::fs::remove_file(inputs.join("host-1.raw")).unwrap();
    }
    let accepted = service
        .start(
            &mut connection,
            &case.meta.id,
            request.clone(),
            &tasks,
            Arc::new(StructureRunCapabilityPort::ordinary()),
        )
        .unwrap();
    for (_, result) in tasks.wait_all(Duration::from_secs(120)) {
        result.unwrap();
    }
    assert_eq!(tasks.task_count(), 0);
    let replay = service.submit(&case, request).unwrap();
    assert!(replay.replayed);
    assert_eq!(replay.job_id, accepted.job_id);
    assert_eq!(replay.owner.key.run_id, accepted.reference.run_id);
    assert_eq!(
        replay.state,
        if remove_one {
            RunState::Partial
        } else {
            RunState::Succeeded
        }
    );
    let job = JobRepo::new(&connection)
        .find_by_id(&replay.job_id)
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "completed");
    assert_eq!(job.failed_count > 0, remove_one);
    let sources = DataSourceRepo::new(&connection);
    let run = StructureRunRepo::new(&connection)
        .get(&replay.owner.key)
        .unwrap()
        .unwrap();
    let submitted: StructureSubmission =
        serde_json::from_value(run.registration.request.payload).unwrap();
    assert_eq!(submitted.inputs.len(), count);
    let expected = count - usize::from(remove_one);
    assert_eq!(sources.find_by_case(&case.meta.id).unwrap().len(), expected);
    let events = StructureRunRepo::new(&connection)
        .list_events(&replay.owner.key, RunPageRequest::default())
        .unwrap();
    let mut running = std::collections::BTreeSet::new();
    let mut finished = 0;
    let mut peak = 0;
    for record in events.entries {
        if let RunEvent::ActivityStateChanged {
            work_key, state, ..
        } = record.event
        {
            match state {
                ActivityState::Running => {
                    assert!(running.insert(work_key));
                    peak = peak.max(running.len());
                }
                ActivityState::Succeeded | ActivityState::Failed => {
                    assert!(running.remove(&work_key));
                    finished += 1;
                    if finished == count {
                        break;
                    }
                }
                _ => {}
            }
        }
    }
    assert_eq!(finished, count);
    assert!(running.is_empty());
    let cpu = source_kernel::resources::default_cpu_budget();
    assert_eq!(peak, workers.unwrap_or(cpu).min(cpu).min(2));
    let mut paths = std::collections::BTreeSet::new();
    for submitted_input in submitted.inputs {
        let StructureInputRef::Intake { intake } = submitted_input else {
            panic!("each new image must have its own intake");
        };
        let input = StructureRunInputRepo::new(&connection)
            .find(&replay.owner, &intake.ticket_id)
            .unwrap()
            .unwrap();
        let Some(capture) = input.result.capture() else {
            assert!(remove_one);
            continue;
        };
        assert_eq!(capture.source.source_id, intake.source_id);
        assert_eq!(capture.source.case_id, case.meta.id.0);
        let id = domain::DataSourceId(intake.source_id);
        assert!(paths.insert(sources.source_path(&id).unwrap()));
        let storage = sources.find_storage(&id).unwrap().unwrap();
        assert_eq!(storage.import_state, "ready");
    }
    assert_eq!(paths.len(), expected);
}
