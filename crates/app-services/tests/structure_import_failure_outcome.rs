#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::source_query::DataSourceSummary;
use domain::{
    structure::{
        MetadataFailure, RunState, StructureBootstrapResult, StructureInputRef,
        StructureSubmission, TargetFailure,
    },
    DataSourceId, DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::{
    import_analysis::ImportAnalysisMode,
    import_pipeline::{source_import_operation_id, ImportEventSink},
    import_precheck::prepare_import_source_config_with_kind,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo,
    job_repo::JobRepo,
    source_capability_repo::SourceCapabilityRepo,
    storage_control_repo::{StorageControlRepo, StorageOperationState},
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{RunCreation, StructureRunRepo},
};
use structure_runtime::{
    structure_import_service::{
        publish_import_outcome, submit_structure_import, StructureImportRequest,
    },
    structure_run_service::{execute_structure_run, StructureRunExecution},
};
use transport::dto::{
    ImportPhaseProgressDto, IndexCacheStatusDto, JobCancellationDto, PartialResultDto,
};

use fixture::Fixture;

struct CancelAtEnumeration {
    token: Arc<AtomicBool>,
    requested: AtomicBool,
}

impl ImportEventSink for CancelAtEnumeration {
    fn job_progress(&self, _: &str, _: u32, detail: &str) {
        if detail == "Enumerating filesystem..." {
            self.requested.store(true, Ordering::Release);
            self.token.store(true, Ordering::Release);
        }
    }

    fn partition_progress(&self, _: &str, _: &str, _: u32, _: u32, _: u32) {}
    fn data_source_imported(&self, _: &str, _: &DataSourceSummary, _: &str) {}
    fn import_phase_progress(&self, _: &ImportPhaseProgressDto) {}
    fn import_partial_result(&self, _: &PartialResultDto) {}
    fn cache_index_status(&self, _: &IndexCacheStatusDto) {}
    fn job_cancellation(&self, _: &JobCancellationDto) {}
}

fn submit(fixture: &Fixture, paths: &[&Path], kind: DataSourceKind) -> (JobId, RunCreation) {
    let jobs = JobRepo::new(&fixture.connection);
    let job = jobs
        .create(&fixture.case_id.0, "Import catalog failure projection")
        .unwrap();
    assert!(jobs.start(&job).unwrap());
    let sources = paths
        .iter()
        .map(|path| {
            prepare_import_source_config_with_kind(
                path.to_str().unwrap(),
                DataSourcePlatform::Linux,
                None,
                Some(kind.clone()),
            )
            .unwrap()
        })
        .collect();
    let run = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources,
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    (job, run)
}

fn execute(fixture: &Fixture, run: &RunCreation) -> RunState {
    execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &run.run.registration.owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap()
}

fn frozen_source_ids(fixture: &Fixture, run: &RunCreation) -> Vec<DataSourceId> {
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    submission
        .inputs
        .iter()
        .map(|input| {
            let StructureInputRef::Intake { intake } = input else {
                panic!("import source did not use authorized intake");
            };
            let stored = StructureRunInputRepo::new(&fixture.connection)
                .find(&run.run.registration.owner, &intake.ticket_id)
                .unwrap()
                .unwrap();
            assert_eq!(stored.owner, run.run.registration.owner);
            let StructureBootstrapResult::Frozen { receipt } = stored.result else {
                panic!("RAW input did not preserve its actual frozen capture");
            };
            assert_eq!(receipt.capture.source.source_id, intake.source_id);
            assert_eq!(receipt.physical.members.len(), 1);
            assert_eq!(
                receipt.logical.logical_sha256,
                receipt.physical.members[0].sha256
            );
            assert_eq!(
                receipt.logical.logical_size,
                receipt.physical.members[0].byte_length
            );
            DataSourceId(intake.source_id.clone())
        })
        .collect()
}

#[test]
fn unsupported_raw_catalog_closes_its_real_source_operation_and_job_after_frozen_input() {
    let fixture = Fixture::new();
    let path = fixture.root.path().join("unsupported.raw");
    std::fs::write(&path, [0x5au8; 4096]).unwrap();
    let (job, run) = submit(&fixture, &[path.as_path()], DataSourceKind::Raw);
    assert_eq!(execute(&fixture, &run), RunState::Failed);
    let id = &frozen_source_ids(&fixture, &run)[0];
    publish_import_outcome(
        &fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Failed,
    )
    .unwrap();
    assert_source_terminal(&fixture, id, &job, "failed", StorageOperationState::Failed);
    let jobs = JobRepo::new(&fixture.connection);
    let saved = jobs.find_by_id(&job).unwrap().unwrap();
    assert_eq!(saved.status, "failed");
    assert!(saved.failed_count > 0);
    assert!(!saved.partial);
    publish_import_outcome(
        &fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Failed,
    )
    .unwrap();
    let repeated = jobs.find_by_id(&job).unwrap().unwrap();
    assert_eq!(
        (repeated.status, repeated.failed_count, repeated.partial),
        (saved.status, saved.failed_count, saved.partial)
    );
}

#[test]
fn unsupported_raw_does_not_change_the_independent_published_catalog_in_the_same_job() {
    let fixture = Fixture::new();
    let failed = fixture.root.path().join("unsupported.raw");
    std::fs::write(&failed, [0x5au8; 4096]).unwrap();
    let failed = failed.canonicalize().unwrap();
    let readable = fixture.root.path().join("readable.raw");
    let iso = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    std::fs::copy(iso, &readable).unwrap();
    let (job, run) = submit(
        &fixture,
        &[failed.as_path(), readable.as_path()],
        DataSourceKind::Raw,
    );
    assert_eq!(execute(&fixture, &run), RunState::Partial);
    publish_import_outcome(
        &fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Partial,
    )
    .unwrap();
    let sources = DataSourceRepo::new(&fixture.connection);
    let ids = frozen_source_ids(&fixture, &run);
    let failed_id = ids
        .iter()
        .find(|id| Path::new(&sources.source_path(id).unwrap()) == failed)
        .unwrap();
    let ready_id = ids.iter().find(|id| *id != failed_id).unwrap();
    assert_source_terminal(
        &fixture,
        failed_id,
        &job,
        "failed",
        StorageOperationState::Failed,
    );
    assert_eq!(
        sources
            .find_storage(ready_id)
            .unwrap()
            .unwrap()
            .import_state,
        "ready"
    );
    let published = StorageControlRepo::new(&fixture.connection)
        .find_operation(&source_import_operation_id(ready_id, &job))
        .unwrap()
        .unwrap();
    assert_eq!(published.state, StorageOperationState::Published);
    assert!(published.expected_batch_digest.is_some());
    let saved = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(saved.status, "completed");
    assert!(saved.partial);
    assert!(saved.failed_count > 0);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&run.run.registration.owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Partial
    );
}

#[test]
fn truncated_e01_bootstrap_closes_the_registered_source_without_a_capture() {
    let fixture = Fixture::new();
    let original = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let path = fixture.root.path().join("truncated.E01");
    std::fs::copy(original, &path).unwrap();
    std::fs::OpenOptions::new()
        .write(true)
        .open(&path)
        .unwrap()
        .set_len(5)
        .unwrap();
    let (job, run) = submit(&fixture, &[path.as_path()], DataSourceKind::E01);
    assert_eq!(execute(&fixture, &run), RunState::Failed);
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    let StructureInputRef::Intake { intake } = &submission.inputs[0] else {
        panic!("E01 import did not use authorized intake");
    };
    let stored = StructureRunInputRepo::new(&fixture.connection)
        .find(&run.run.registration.owner, &intake.ticket_id)
        .unwrap()
        .unwrap();
    let StructureBootstrapResult::Failed { failure, .. } = &stored.result else {
        panic!("truncated E01 did not retain its bootstrap failure");
    };
    assert_eq!(
        failure,
        &TargetFailure::CorruptMetadata {
            reason: MetadataFailure::Truncated,
        }
    );
    assert!(stored.result.capture().is_none());
    let id = DataSourceId(intake.source_id.clone());
    assert_eq!(
        DataSourceRepo::new(&fixture.connection)
            .find_storage(&id)
            .unwrap()
            .unwrap()
            .import_state,
        "freezing"
    );
    publish_import_outcome(
        &fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Failed,
    )
    .unwrap();
    assert_source_terminal(&fixture, &id, &job, "failed", StorageOperationState::Failed);
    let storage = DataSourceRepo::new(&fixture.connection)
        .find_storage(&id)
        .unwrap()
        .unwrap();
    assert!(storage
        .last_error
        .unwrap()
        .contains(&serde_json::to_string(failure).unwrap()));
    let revisions: u64 = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM source_revisions WHERE source_id=?1",
            [&id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(revisions, 0);
    let saved = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(saved.status, "failed");
    assert_eq!(saved.failed_count, 1);
}

#[test]
fn cancellation_during_raw_catalog_enumeration_closes_every_registered_entity_as_cancelled() {
    let fixture = Fixture::new();
    let path = fixture.root.path().join("cancelled.raw");
    let iso = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    std::fs::copy(iso, &path).unwrap();
    let (job, run) = submit(&fixture, &[path.as_path()], DataSourceKind::Raw);
    let cancel = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(CancelAtEnumeration {
        token: cancel.clone(),
        requested: AtomicBool::new(false),
    });
    let capabilities = StructureRunCapabilityPort::ordinary().with_import_events(sink.clone());
    let state = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &run.run.registration.owner,
        cancel: &cancel,
        capabilities: &capabilities,
    })
    .unwrap();
    assert!(sink.requested.load(Ordering::Acquire));
    assert_eq!(state, RunState::Cancelled);
    let id = &frozen_source_ids(&fixture, &run)[0];
    publish_import_outcome(
        &fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        state,
    )
    .unwrap();
    assert_source_terminal(
        &fixture,
        id,
        &job,
        "cancelled",
        StorageOperationState::Cancelled,
    );
    let saved = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(saved.status, "cancelled");
    assert_eq!(saved.failed_count, 0);
}

fn assert_source_terminal(
    fixture: &Fixture,
    id: &DataSourceId,
    job: &JobId,
    state: &str,
    operation_state: StorageOperationState,
) {
    let storage = DataSourceRepo::new(&fixture.connection)
        .find_storage(id)
        .unwrap()
        .unwrap();
    let control = StorageControlRepo::new(&fixture.connection);
    let operation = control
        .find_operation(&source_import_operation_id(id, job))
        .unwrap()
        .unwrap();
    assert_eq!(
        storage.import_state, state,
        "source last_error: {:?}; operation: {:?}",
        storage.last_error, operation
    );
    assert!(storage.last_error.is_some());
    assert_eq!(operation.state, operation_state);
    assert!(operation.last_error_code.is_some());
    assert!(control
        .list_open_operations(&fixture.case_id.0)
        .unwrap()
        .iter()
        .all(|open| open.source_id.as_deref() != Some(id.0.as_str())));
    let capabilities = SourceCapabilityRepo::new(&fixture.connection);
    for capability in ["artifacts", "timeline"] {
        let row = capabilities
            .get(&fixture.case_id.0, &id.0, capability)
            .unwrap()
            .unwrap();
        assert_eq!(row.state, state);
    }
}
