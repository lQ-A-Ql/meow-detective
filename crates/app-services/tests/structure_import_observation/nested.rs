use app_services::evidence::register_fixed_vhd_range;
use app_services::evidence::NestedEvidenceError;
use app_services::evidence::NestedEvidenceMaterialized;
use app_services::tasks as evidence_tasks;
use app_services::tasks::EvidenceTaskError;
use app_services::tasks::EvidenceTaskPlan;
use domain::error::ServiceErrorCategory;
use domain::{
    evidence_task::{
        EvidenceTaskRequest, EvidenceTaskResult, EvidenceTaskState, NestedImportRequest,
        NestedMaterialized, TaskInputIdentity,
    },
    DataSourceId,
};
use import_core::catalog::build_native_catalog;
use import_core::catalog::published_catalog_result;
use import_core::catalog::CatalogInputPolicy;
use import_core::catalog::NativeCatalogRequest;
use persistence_source::repositories::FileRepo;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::JobSummaryRow;
use persistence_sqlite::repositories::SourceRevisionRepo;
use structure_runtime::runs::execute_and_publish;

use super::*;

fn parent(fixture: &mut Fixture) -> EvidenceTaskPlan {
    let path = fixture.root.path().join("nested-parent");
    std::fs::create_dir(&path).unwrap();
    let mut bytes = testing::builders::minimal_ext4_image();
    let size = bytes.len() as u64;
    let mut footer = [0u8; 512];
    footer[..8].copy_from_slice(b"conectix");
    footer[12..16].copy_from_slice(&0x0001_0000u32.to_be_bytes());
    footer[16..24].copy_from_slice(&u64::MAX.to_be_bytes());
    footer[40..48].copy_from_slice(&size.to_be_bytes());
    footer[48..56].copy_from_slice(&size.to_be_bytes());
    footer[60..64].copy_from_slice(&2u32.to_be_bytes());
    let sum: u32 = footer.iter().map(|byte| u32::from(*byte)).sum();
    footer[64..68].copy_from_slice(&(!sum).to_be_bytes());
    bytes.extend_from_slice(&footer);
    std::fs::write(path.join("child.vhd"), bytes).unwrap();
    let source = evidence_access::datasource_service::attach_data_source_with_storage(
        &fixture.connection,
        &fixture.case_id,
        "Native nested parent",
        &path,
        DataSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
        None,
    )
    .unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Parent native catalog")
        .unwrap();
    build_native_catalog(NativeCatalogRequest {
        connection: &mut fixture.connection,
        case_id: &fixture.case_id,
        case_root: fixture.root.path(),
        source: &source,
        job_id: &job,
        import_config: config(&path, DataSourceKind::LogicalDirectory),
        input_policy: CatalogInputPolicy::Observe(domain::structure::AcquisitionId(
            source.id.0.clone(),
        )),
        cancel: &Arc::new(AtomicBool::new(false)),
        deadline_unix_ms: None,
        max_workers: Some(1),
        event_sink: None,
        profiler: None,
        validate_publication: None,
    })
    .unwrap();
    let control = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &source.id,
    )
    .unwrap();
    let entry = FileRepo::new(&control)
        .find_by_partition_and_path(&source.id, 0, "child.vhd")
        .unwrap()
        .unwrap();
    let file_ref = evidence_access::file_service::get_file_metadata_for_case(
        &fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &persistence_source::control::encode_source_scoped_id(&source.id, &entry.id.0),
    )
    .unwrap()
    .evidence_ref;
    evidence_tasks::plan(
        &mut fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        EvidenceTaskRequest::NestedImport(NestedImportRequest { file_ref }),
        None,
    )
    .unwrap()
}

fn register(
    fixture: &mut Fixture,
    plan: &EvidenceTaskPlan,
    cancelled: bool,
) -> Result<NestedEvidenceMaterialized, NestedEvidenceError> {
    let EvidenceTaskRequest::NestedImport(request) = &plan.request else {
        unreachable!()
    };
    let TaskInputIdentity::Source {
        input_fingerprint, ..
    } = &plan.task.input
    else {
        unreachable!()
    };
    register_fixed_vhd_range(
        &mut fixture.connection,
        fixture.root.path(),
        &fixture.case_id,
        &request.file_ref,
        input_fingerprint,
        &AtomicBool::new(cancelled),
    )
}

fn nested(
    fixture: &Fixture,
    registered: NestedEvidenceMaterialized,
) -> (ImportSourceConfig, NestedMaterialized) {
    let id = DataSourceId(registered.result.derived_data_source_id.clone());
    let child = DataSourceRepo::new(&fixture.connection)
        .find_by_case(&fixture.case_id)
        .unwrap()
        .into_iter()
        .find(|source| source.id == id)
        .unwrap();
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case_id.0, &id.0)
        .is_err());
    let mut config = ImportSourceConfig::for_nested_range(&child, DataSourcePlatform::Linux);
    config.prepared_probe = registered.probe;
    (config, registered.result)
}

fn execute_published(
    fixture: &mut Fixture,
    run: &RunCreation,
    cancelled: bool,
) -> Result<RunState, structure_runtime::runs::StructureRunControlError> {
    execute_and_publish(
        StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &run.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(cancelled)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        },
        None,
        || {},
    )
}

fn assert_job_unchanged(fixture: &Fixture, before: &JobSummaryRow) {
    let after = JobRepo::new(&fixture.connection)
        .find_by_id(&before.id)
        .unwrap()
        .unwrap();
    assert_eq!(
        (
            &after.status,
            after.progress,
            &after.detail,
            after.warning_count,
            after.skipped_count,
            after.failed_count,
            after.partial,
            &after.finished_at,
        ),
        (
            &before.status,
            before.progress,
            &before.detail,
            before.warning_count,
            before.skipped_count,
            before.failed_count,
            before.partial,
            &before.finished_at,
        ),
    );
}

#[test]
fn registered_nested_range_without_a_revision_imports_through_its_first_authorized_observation() {
    let mut fixture = Fixture::new();
    let plan = parent(&mut fixture);
    let registered = register(&mut fixture, &plan, false).unwrap();
    let (config, mut nested) = nested(&fixture, registered);
    assert!(config.profile.is_none());
    let job = JobId(plan.task.task_id.clone());
    let jobs = JobRepo::new(&fixture.connection);
    assert!(jobs.start(&job).unwrap());
    let run = submit(&mut fixture, config.clone(), &job);
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    assert!(matches!(
        &submission.inputs[0],
        StructureInputRef::Intake { .. }
    ));
    let options = &submission.import_options.as_ref().unwrap().sources[0];
    assert_eq!(options.profile.as_deref(), Some("nested_range"));
    assert_eq!(options.platform, DataSourcePlatform::Linux);
    let state = execute_published(&mut fixture, &run, false).unwrap();
    assert_eq!(
        state,
        RunState::Succeeded,
        "persisted bootstrap result: {:?}",
        result(&fixture, &run)
    );
    let StructureBootstrapResult::Observed { receipt } = result(&fixture, &run) else {
        panic!("nested bootstrap has no native observation")
    };
    let catalog = published_catalog_result(
        &fixture.connection,
        fixture.root.path(),
        &receipt.capture,
        &AtomicBool::new(false),
    )
    .unwrap();
    assert_eq!(catalog.publication.attempt_id, job.0);
    assert!(catalog.counts.files >= 2);
    let published = JobRepo::new(&fixture.connection)
        .find_by_id(&job)
        .unwrap()
        .unwrap();
    assert_eq!(published.status, "completed");
    assert_eq!(published.progress, 100);
    assert_eq!(published.detail, "Import completed");
    assert!(!published.partial);
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .find_by_job(&job.0)
            .unwrap()
            .unwrap()
            .registration
            .owner,
        run.run.registration.owner
    );
    nested.import_state = "ready".into();
    nested.import_job_id = Some(job.0.clone());
    let expected = serde_json::to_value(EvidenceTaskResult::NestedImport(nested.clone())).unwrap();
    evidence_tasks::finish(
        &mut fixture.connection,
        &fixture.case_id,
        &job.0,
        &plan.input,
        &Ok(EvidenceTaskResult::NestedImport(nested)),
    )
    .unwrap();
    let completed = evidence_tasks::get(&fixture.connection, &fixture.case_id, &job.0).unwrap();
    assert_eq!(completed.state, EvidenceTaskState::Completed);
    assert!(completed.error_code.is_none());
    assert_eq!(
        (completed.bytes_processed, completed.total_bytes),
        (receipt.content.logical_size, receipt.content.logical_size)
    );
    assert_eq!(
        serde_json::to_value(completed.result.unwrap()).unwrap(),
        expected
    );
    assert_job_unchanged(&fixture, &published);
    assert_eq!(
        published_catalog_result(
            &fixture.connection,
            fixture.root.path(),
            &receipt.capture,
            &AtomicBool::new(false),
        )
        .unwrap(),
        catalog
    );
    let repeated = submit(&mut fixture, config, &job);
    assert!(!repeated.created);
    assert_eq!(repeated.run.registration.owner, run.run.registration.owner);
}

#[test]
fn nested_registration_failure_before_a_run_finishes_the_original_evidence_task_job() {
    for cancelled in [false, true] {
        let mut fixture = Fixture::new();
        let plan = parent(&mut fixture);
        let job = JobId(plan.task.task_id.clone());
        let jobs = JobRepo::new(&fixture.connection);
        assert!(jobs.start(&job).unwrap());
        if !cancelled {
            std::fs::remove_file(fixture.root.path().join("nested-parent/child.vhd")).unwrap();
        }
        let error = register(&mut fixture, &plan, cancelled).err().unwrap();
        assert_eq!(matches!(&error, NestedEvidenceError::Cancelled), cancelled);
        let error = EvidenceTaskError::from(error);
        let code = error.code().unwrap_or("EVIDENCE_TASK_FAILED");
        assert!(StructureRunRepo::new(&fixture.connection)
            .find_by_job(&job.0)
            .unwrap()
            .is_none());
        evidence_tasks::finish(
            &mut fixture.connection,
            &fixture.case_id,
            &job.0,
            &plan.input,
            &Err(error),
        )
        .unwrap();
        let task = evidence_tasks::get(&fixture.connection, &fixture.case_id, &job.0).unwrap();
        let state = if cancelled { "cancelled" } else { "failed" };
        assert_eq!(task.state.as_str(), state);
        assert_eq!(task.error_code.as_deref(), Some(code));
        assert!(task.result.is_none());
        let saved = JobRepo::new(&fixture.connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap();
        assert_eq!(saved.status, state);
        assert!(saved.finished_at.is_some());
    }
}

#[test]
fn published_nested_failure_and_cancellation_survive_outer_evidence_task_finish() {
    for cancelled in [false, true] {
        let mut fixture = Fixture::new();
        let plan = parent(&mut fixture);
        let registered = register(&mut fixture, &plan, false).unwrap();
        let (config, _) = nested(&fixture, registered);
        let job = JobId(plan.task.task_id.clone());
        let jobs = JobRepo::new(&fixture.connection);
        assert!(jobs.start(&job).unwrap());
        let run = submit(&mut fixture, config, &job);
        if !cancelled {
            std::fs::remove_file(fixture.root.path().join("nested-parent/child.vhd")).unwrap();
        }
        let outcome = execute_published(&mut fixture, &run, cancelled);
        let error = if cancelled {
            assert_eq!(outcome.unwrap(), RunState::Cancelled);
            EvidenceTaskError::Cancelled
        } else {
            let error = outcome.unwrap_err();
            assert!(matches!(
                &error,
                structure_runtime::runs::StructureRunControlError::Execution(_)
            ));
            EvidenceTaskError::from(error)
        };
        let saved_run = StructureRunRepo::new(&fixture.connection)
            .find_by_job(&job.0)
            .unwrap()
            .unwrap();
        assert_eq!(
            saved_run.state,
            if cancelled {
                RunState::Cancelled
            } else {
                RunState::Interrupted
            }
        );
        let published = JobRepo::new(&fixture.connection)
            .find_by_id(&job)
            .unwrap()
            .unwrap();
        let state = if cancelled { "cancelled" } else { "failed" };
        assert_eq!(published.status, state);
        let code = error.code().unwrap_or("EVIDENCE_TASK_FAILED");
        evidence_tasks::finish(
            &mut fixture.connection,
            &fixture.case_id,
            &job.0,
            &plan.input,
            &Err(error),
        )
        .unwrap();
        let task = evidence_tasks::get(&fixture.connection, &fixture.case_id, &job.0).unwrap();
        assert_eq!(task.state.as_str(), state);
        assert_eq!(task.error_code.as_deref(), Some(code));
        assert!(task.result.is_none());
        assert_job_unchanged(&fixture, &published);
    }
}
