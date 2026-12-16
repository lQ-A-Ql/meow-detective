#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;

use std::{
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use app_services::import::StructureRunCapabilityPort;
use domain::import::{ImportPhaseProgress, IndexCacheStatus, JobCancellation, PartialResult};
use domain::source_query::DataSourceSummary;
use domain::{
    structure::{
        canonical_identity, CapabilityKind, MetadataFailure, RunState, StructureBootstrapResult,
        StructureGoal, StructureGoalFailure, StructureInputRef, StructureSubmission, TargetFailure,
        TargetStatus,
    },
    DataSourceId, DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::catalog::source_import_operation_id;
use import_core::catalog::ImportEventSink;
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::SourceCapabilityRepo;
use persistence_sqlite::repositories::StorageControlRepo;
use persistence_sqlite::repositories::StorageOperationState;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::publish_import_outcome;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;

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
    fn import_phase_progress(&self, _: &ImportPhaseProgress) {}
    fn import_partial_result(&self, _: &PartialResult) {}
    fn cache_index_status(&self, _: &IndexCacheStatus) {}
    fn job_cancellation(&self, _: &JobCancellation) {}
}

fn submit(fixture: &mut Fixture, paths: &[&Path], kind: DataSourceKind) -> (JobId, RunCreation) {
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import catalog failure projection")
        .unwrap();
    assert!(JobRepo::new(&fixture.connection).start(&job).unwrap());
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
        connection: &mut fixture.connection,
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

fn execute(fixture: &mut Fixture, run: &RunCreation) -> RunState {
    execute_structure_run(StructureRunExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &run.run.registration.owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap()
}

fn observed_source_ids(fixture: &Fixture, run: &RunCreation) -> Vec<DataSourceId> {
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
            let StructureBootstrapResult::Observed { receipt } = stored.result else {
                panic!("RAW input did not preserve its actual observation");
            };
            receipt.validate().unwrap();
            assert_eq!(receipt.capture.source.source_id, intake.source_id);
            assert_eq!(receipt.content.acquisition_id, intake.acquisition_id);
            assert!(receipt.content.logical_sha256.is_none());
            assert!(receipt.content.container_sha256.is_none());
            let source_path = DataSourceRepo::new(&fixture.connection)
                .source_path(&DataSourceId(intake.source_id.clone()))
                .unwrap();
            assert_eq!(
                receipt.content.logical_size,
                std::fs::metadata(source_path).unwrap().len()
            );
            DataSourceId(intake.source_id.clone())
        })
        .collect()
}

#[test]
fn unsupported_raw_catalog_closes_its_real_source_operation_and_job_after_observed_input() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("unsupported.raw");
    std::fs::write(&path, [0x5au8; 4096]).unwrap();
    let (job, run) = submit(&mut fixture, &[path.as_path()], DataSourceKind::Raw);
    assert_eq!(execute(&mut fixture, &run), RunState::Partial);
    let id = &observed_source_ids(&fixture, &run)[0];
    assert_missing_catalog_goal(&fixture, &run, id);
    publish_import_outcome(
        &mut fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Partial,
    )
    .unwrap();
    assert_source_terminal(&fixture, id, &job, "failed", StorageOperationState::Failed);
    let saved = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(saved.status, "completed");
    assert_eq!(saved.failed_count, 1);
    assert!(saved.partial);
    publish_import_outcome(
        &mut fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Partial,
    )
    .unwrap();
    let repeated = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(
        (repeated.status, repeated.failed_count, repeated.partial),
        (saved.status, saved.failed_count, saved.partial)
    );
}

#[test]
fn unsupported_raw_does_not_change_the_independent_published_catalog_in_the_same_job() {
    let mut fixture = Fixture::new();
    let failed = fixture.root.path().join("unsupported.raw");
    std::fs::write(&failed, [0x5au8; 4096]).unwrap();
    let failed = failed.canonicalize().unwrap();
    let readable = fixture.root.path().join("readable.raw");
    let iso = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    std::fs::copy(iso, &readable).unwrap();
    let (job, run) = submit(
        &mut fixture,
        &[failed.as_path(), readable.as_path()],
        DataSourceKind::Raw,
    );
    assert_eq!(execute(&mut fixture, &run), RunState::Partial);
    publish_import_outcome(
        &mut fixture.connection,
        fixture.root.path(),
        &run.run.registration.owner,
        RunState::Partial,
    )
    .unwrap();
    let sources = DataSourceRepo::new(&fixture.connection);
    let ids = observed_source_ids(&fixture, &run);
    let failed_id = ids
        .iter()
        .find(|id| Path::new(&sources.source_path(id).unwrap()) == failed)
        .unwrap();
    let ready_id = ids.iter().find(|id| *id != failed_id).unwrap();
    assert_missing_catalog_goal(&fixture, &run, failed_id);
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
    assert_eq!(saved.failed_count, 1);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&run.run.registration.owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Partial
    );
}

fn assert_missing_catalog_goal(fixture: &Fixture, run: &RunCreation, source: &DataSourceId) {
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    let input = submission
        .inputs
        .iter()
        .find(|input| input.source_id() == source.0)
        .unwrap();
    let StructureInputRef::Intake { intake } = input else {
        panic!("a RAW input requires its authorized observation");
    };
    let stored = StructureRunInputRepo::new(&fixture.connection)
        .find(&run.run.registration.owner, &intake.ticket_id)
        .unwrap()
        .unwrap();
    let consumer =
        canonical_identity("source-capture-v1", stored.result.capture().unwrap()).unwrap();
    let goals = StructureRunRepo::new(&fixture.connection)
        .goal_results(
            &run.run.registration.owner.key,
            &run.run.registration.owner.attempt_id,
        )
        .unwrap();
    let inventory = goals
        .iter()
        .find(|goal| goal.consumer_id == consumer && goal.goal == StructureGoal::Inventory)
        .unwrap();
    assert_eq!(inventory.status, TargetStatus::Verified);
    assert!(!inventory.evidence_ids.is_empty());
    let analysis = goals
        .iter()
        .find(|goal| {
            goal.consumer_id == consumer
                && goal.goal == StructureGoal::Analyze
                && goal.profile_id.as_deref() == Some("native-import")
        })
        .unwrap();
    assert_eq!(analysis.status, TargetStatus::NeedsEvidence);
    assert!(analysis.evidence_ids.is_empty());
    assert_eq!(
        analysis.error,
        Some(StructureGoalFailure::Target {
            failure: TargetFailure::MissingCapabilities {
                capabilities: std::collections::BTreeSet::from([CapabilityKind::Namespace]),
            },
        })
    );
}

#[test]
fn truncated_e01_bootstrap_closes_the_registered_source_without_a_capture() {
    let mut fixture = Fixture::new();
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
    let (job, run) = submit(&mut fixture, &[path.as_path()], DataSourceKind::E01);
    assert_eq!(execute(&mut fixture, &run), RunState::Failed);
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
        &mut fixture.connection,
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
    assert_eq!(
        storage.last_error.as_deref(),
        Some(
            import_core::catalog::NativeCatalogError::TargetFailure(failure.clone())
                .to_string()
                .as_str()
        )
    );
    let revisions: u64 =
        persistence_sqlite::test_fixtures::run_source_revision_count(&fixture.connection, &id.0)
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
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("cancelled.raw");
    let iso = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-medium/iso/medium.iso");
    std::fs::copy(iso, &path).unwrap();
    let (job, run) = submit(&mut fixture, &[path.as_path()], DataSourceKind::Raw);
    let cancel = Arc::new(AtomicBool::new(false));
    let sink = Arc::new(CancelAtEnumeration {
        token: cancel.clone(),
        requested: AtomicBool::new(false),
    });
    let capabilities = StructureRunCapabilityPort::ordinary().with_import_events(sink.clone());
    let state = execute_structure_run(StructureRunExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &run.run.registration.owner,
        cancel: &cancel,
        capabilities: &capabilities,
    })
    .unwrap();
    assert!(sink.requested.load(Ordering::Acquire));
    assert_eq!(state, RunState::Cancelled);
    let id = &observed_source_ids(&fixture, &run)[0];
    publish_import_outcome(
        &mut fixture.connection,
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
