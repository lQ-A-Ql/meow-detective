#[path = "../../structure-runtime/tests/support/structure_case_fixture.rs"]
mod fixture;

use std::{
    fs::File,
    io::Write,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::{
    structure::{
        ConflictReason, RunState, StructureBootstrapResult, StructureInputRef, StructureSubmission,
        TargetFailure,
    },
    DataSourceKind, DataSourcePlatform, JobId,
};
use import_core::pipeline::prepare_import_source_config_with_kind;
use import_core::pipeline::ImportSourceConfig;
use import_core::processing::ImportAnalysisMode;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::RunCreation;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::submit_structure_import;
use structure_runtime::intake::StructureImportRequest;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::StructureRunExecution;

use fixture::Fixture;

#[path = "structure_import_observation/diagnostics.rs"]
mod diagnostics;
#[path = "structure_import_observation/nested.rs"]
mod nested;

fn submit(fixture: &mut Fixture, config: ImportSourceConfig, job: &JobId) -> RunCreation {
    submit_structure_import(StructureImportRequest {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: job,
        client_request_key: job.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap()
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
    .unwrap_or_else(|error| diagnostics::execution_failed(fixture, run, error))
}

fn config(path: &Path, kind: DataSourceKind) -> ImportSourceConfig {
    prepare_import_source_config_with_kind(
        path.to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(kind),
    )
    .unwrap()
}

fn result(fixture: &Fixture, run: &RunCreation) -> StructureBootstrapResult {
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    let StructureInputRef::Intake { intake } = &submission.inputs[0] else {
        panic!("native source has no intake authorization")
    };
    StructureRunInputRepo::new(&fixture.connection)
        .find(&run.run.registration.owner, &intake.ticket_id)
        .unwrap()
        .unwrap()
        .result
}

#[test]
fn logical_directory_import_executes_observation_with_the_actual_run_job_and_original_receipt() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("directory");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("original.txt"), b"production directory evidence").unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import native directory")
        .unwrap();
    let config = config(&path, DataSourceKind::LogicalDirectory);
    let run = submit(&mut fixture, config.clone(), &job);
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    assert_eq!(
        submission.resource_policy.bytes,
        source_kernel::resources::process_resource_policy().root_bytes
    );
    assert_eq!(submission.resource_policy.readers, u32::MAX);
    assert_eq!(submission.resource_policy.handles, u32::MAX);
    assert_eq!(submission.resource_policy.io_domains, u32::MAX);
    assert_eq!(
        submission.resource_policy.cpu,
        source_kernel::resources::default_cpu_budget() as u32
    );
    let options = submission.import_options.as_ref().unwrap();
    assert_eq!(options.max_import_workers, Some(1));
    assert_eq!(options.max_analysis_workers, Some(1));
    assert_eq!(execute(&mut fixture, &run), RunState::Succeeded);
    let result = result(&fixture, &run);
    let StructureBootstrapResult::Observed { receipt } = &result else {
        panic!("directory bootstrap has no native observation")
    };
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
    let catalog = import_core::catalog::published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &receipt.capture,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(catalog.publication.attempt_id, job.0);
    assert_eq!(catalog.capture, receipt.capture);
    assert_eq!(catalog.counts.files, 1);
    assert_eq!(catalog.counts.total_bytes, 29);
    let repeated = submit(&mut fixture, config, &job);
    assert!(!repeated.created);
    assert_eq!(repeated.run.registration.owner, run.run.registration.owner);
    assert_eq!(
        repeated.run.registration.request,
        run.run.registration.request
    );
    let stored_submission: StructureSubmission =
        serde_json::from_value(repeated.run.registration.request.payload).unwrap();
    assert_eq!(
        stored_submission.resource_policy,
        submission.resource_policy
    );
    let stored = StructureRunRepo::new(&fixture.connection)
        .get(&run.run.registration.owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(stored.state, RunState::Succeeded);
}

#[test]
fn gzip_import_reuses_the_native_archive_catalog_during_observation() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("archive.txt.gz");
    let mut archive =
        flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
    archive.write_all(b"actual archive evidence").unwrap();
    archive.finish().unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import native archive")
        .unwrap();
    let run = submit(
        &mut fixture,
        config(&path, DataSourceKind::LogicalArchive),
        &job,
    );
    assert_eq!(execute(&mut fixture, &run), RunState::Succeeded);
    let StructureBootstrapResult::Observed { receipt } = result(&fixture, &run) else {
        panic!("archive bootstrap has no native observation")
    };
    assert_eq!(receipt.content.logical_size, 23);
    assert!(receipt.content.logical_sha256.is_none());
    assert!(receipt.content.container_sha256.is_none());
}

#[test]
fn changed_native_input_keeps_the_specific_conflict_in_the_run_input_result() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("changed.txt.gz");
    let mut archive =
        flate2::write::GzEncoder::new(File::create(&path).unwrap(), flate2::Compression::default());
    archive.write_all(b"original archive").unwrap();
    archive.finish().unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Import changed archive")
        .unwrap();
    let run = submit(
        &mut fixture,
        config(&path, DataSourceKind::LogicalArchive),
        &job,
    );
    std::fs::OpenOptions::new()
        .append(true)
        .open(path)
        .unwrap()
        .write_all(b"changed")
        .unwrap();
    assert_eq!(execute(&mut fixture, &run), RunState::Failed);
    assert_eq!(
        result(&fixture, &run).failure(),
        Some(&TargetFailure::Conflicted {
            reason: ConflictReason::InputChanged,
        })
    );
}
