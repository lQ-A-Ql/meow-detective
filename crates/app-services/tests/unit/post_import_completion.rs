use super::*;
use domain::{
    structure::{canonical_identity_digest, RunKey, RunRequestEnvelope},
    CaseId, CaseMeta, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    CaseRepo, DataSourceRepo, JobRepo, RunRegistration, SourceCapabilityRepo, StructureRunRepo,
};
use source_kernel::task_runtime::TaskManager;
use std::sync::atomic::AtomicBool;
use structure_runtime::RunLifecyclePort;

#[test]
fn interrupted_processing_settles_on_the_supplied_writer_without_reopening_the_case_path() {
    let root = tempfile::tempdir().unwrap();
    let mut writer = CaseWriteSession::open_in_memory().unwrap();
    writer.run_migrations().unwrap();
    let case = CaseId("processing-case".into());
    let source = DataSourceId("processing-source".into());
    let now = chrono::Utc::now();
    CaseRepo::new(&writer)
        .create(&CaseMeta {
            id: case.clone(),
            name: "Post-import completion".into(),
            number: None,
            examiner: None,
            notes: None,
            created_at: now,
            updated_at: now,
        })
        .unwrap();
    DataSourceRepo::new(&writer)
        .insert_with_storage(
            &case,
            &DataSource {
                id: source.clone(),
                name: "Source".into(),
                kind: DataSourceKind::LogicalDirectory,
                source_path: root.path().to_owned(),
                imported_at: now,
                provenance: DataSourceProvenance::unknown(),
            },
            &persistence_source::control::source_storage(&source.0, Some("linux"), None),
        )
        .unwrap();
    let job = JobRepo::new(&writer)
        .create(&case.0, "Source processing")
        .unwrap();
    let owner = RunOwner {
        key: RunKey {
            case_id: case.0.clone(),
            run_id: "run".into(),
        },
        attempt_id: "attempt".into(),
        owner_id: "owner".into(),
    };
    let payload = serde_json::json!({"caseId": case.0});
    let runs = StructureRunRepo::new(&writer);
    runs.create(&RunRegistration {
        owner: owner.clone(),
        client_request_key: "request".into(),
        request: RunRequestEnvelope::from_json(
            "test-v1",
            canonical_identity_digest("test-v1", &payload).unwrap(),
            &payload.to_string(),
        )
        .unwrap(),
        engine_version: "test".into(),
        policy_version: "test".into(),
        job_id: Some(job.0.clone()),
    })
    .unwrap();
    runs.transition(&owner, RunState::Queued, RunState::Interrupted)
        .unwrap();

    let work = Work {
        runtime: PostImportRuntime {
            tasks: Arc::new(TaskManager::new()),
            capabilities: Arc::new(StructureRunCapabilityPort::ordinary()),
            events: None,
        },
        source: source.0.clone(),
        kind: ExecutableCapability::Artifacts,
        root: root.path().to_owned(),
        job: job.clone(),
        owner: owner.clone(),
    };
    let lifecycle = ProcessingRunLifecycle {
        progress: Arc::new(super::super::progress::CapabilityProgress::new(&work)),
        work,
    };
    StructureRunCapabilityPort::ordinary()
        .with_processing_run(Arc::new(lifecycle))
        .finish_run_task(
            &mut writer,
            RunTaskCompletion {
                case_root: root.path(),
                owner: &owner,
                job: &job,
                cancel: &Arc::new(AtomicBool::new(false)),
                state: RunState::Interrupted,
            },
        )
        .unwrap();

    let stored = SourceCapabilityRepo::new(&writer)
        .get(&case.0, &source.0, "artifacts")
        .unwrap()
        .unwrap();
    assert_eq!(
        (stored.state.as_str(), stored.phase.as_deref()),
        ("failed", Some("done"))
    );
    assert!(!root.path().join("app.db").exists());
}
