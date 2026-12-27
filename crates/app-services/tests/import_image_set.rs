use std::sync::Arc;
use std::time::Duration;

use app_services::import::{
    ImportAnalysisMode, ImportRequest, ImportService, ImportSettings, ImportSourceKind,
    StructureRunCapabilityPort,
};
use domain::structure::{RunState, StructureInputRef, StructureSubmission};
use domain::DataSourcePlatform;
use persistence_sqlite::repositories::{
    DataSourceRepo, JobRepo, StructureRunInputRepo, StructureRunRepo,
};
use source_kernel::task_runtime::TaskManager;

#[test]
fn six_linux_images_publish_independent_sources_and_replay_one_job() {
    let directory = tempfile::tempdir().unwrap();
    let inputs = directory.path().join("inputs");
    std::fs::create_dir(&inputs).unwrap();
    for index in 0..6 {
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
        client_request_key: "six-independent-images".into(),
        source_path: inputs.to_str().unwrap().into(),
        source_kind: ImportSourceKind::LinuxEvidenceSet,
        platform: DataSourcePlatform::Linux,
        profile: None,
        settings: ImportSettings {
            analysis_mode: ImportAnalysisMode::MetadataOnly,
            max_import_workers: None,
            max_analysis_workers: None,
        },
    };
    let service = ImportService::new();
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
    assert_eq!(replay.state, RunState::Succeeded);
    let job = JobRepo::new(&connection)
        .find_by_id(&replay.job_id)
        .unwrap()
        .unwrap();
    assert_eq!(job.status, "completed");
    assert_eq!(job.failed_count, 0);
    let sources = DataSourceRepo::new(&connection);
    let run = StructureRunRepo::new(&connection)
        .get(&replay.owner.key)
        .unwrap()
        .unwrap();
    let submitted: StructureSubmission =
        serde_json::from_value(run.registration.request.payload).unwrap();
    assert_eq!(submitted.inputs.len(), 6);
    assert_eq!(sources.find_by_case(&case.meta.id).unwrap().len(), 6);
    let mut paths = std::collections::BTreeSet::new();
    for submitted_input in submitted.inputs {
        let StructureInputRef::Intake { intake } = submitted_input else {
            panic!("each new image must have its own intake");
        };
        let input = StructureRunInputRepo::new(&connection)
            .find(&replay.owner, &intake.ticket_id)
            .unwrap()
            .unwrap();
        let capture = input.result.capture().unwrap();
        assert_eq!(capture.source.source_id, intake.source_id);
        assert_eq!(capture.source.case_id, case.meta.id.0);
        let id = domain::DataSourceId(intake.source_id);
        assert!(paths.insert(sources.source_path(&id).unwrap()));
        let storage = sources.find_storage(&id).unwrap().unwrap();
        assert_eq!(storage.import_state, "ready");
    }
}
