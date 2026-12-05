use domain::structure::{
    AcquisitionId, RunOwner, SourceCaptureRef, StructureBootstrapResult,
    StructureImportAnalysisMode, StructureInputRef, StructureSubmission,
};
use persistence_sqlite::repositories::case_repo::CaseRepo;
use source_kernel::active_case::ActiveCase;
use structure_runtime::{
    structure_run_query_service::StructureRunQueryService,
    structure_run_service::{submit_structure_run, StructureRunServiceError},
};
use transport::dto::{
    StructureRunInputRequestDto, StructureRunPageRequestDto, StructureRunRequestDto,
    StructureRunStateDto,
};

use super::*;

#[test]
fn local_disk_submission_is_queryable_and_preserves_explicit_import_settings() {
    let fixture = Fixture::new();
    let config = prepare_import_source_config_with_kind(
        r"\\.\PhysicalDrive0",
        DataSourcePlatform::Windows,
        Some("windows-system".into()),
        Some(DataSourceKind::LocalDisk),
    )
    .unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Authorize local disk import")
        .unwrap();
    let created = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(2),
        analysis_mode: ImportAnalysisMode::FullContent,
    })
    .unwrap();
    let submission: StructureSubmission =
        serde_json::from_value(created.run.registration.request.payload).unwrap();
    let options = submission.import_options.unwrap();
    assert_eq!(
        options.analysis_mode,
        StructureImportAnalysisMode::FullContent
    );
    assert_eq!(options.max_import_workers, Some(1));
    assert_eq!(options.max_analysis_workers, Some(2));
    assert_eq!(options.sources.len(), 1);
    let source = &options.sources[0];
    assert_eq!(source.source_kind, DataSourceKind::LocalDisk);
    assert_eq!(source.platform, DataSourcePlatform::Windows);
    assert_eq!(source.profile.as_deref(), Some("windows-system"));
    assert!(source.import_set.is_none());
    assert_eq!(submission.inputs[0].source_id(), source.source_id);
    let owner = &created.run.registration.owner;
    let summary = StructureRunQueryService::new()
        .get_run(
            &active(&fixture),
            &StructureRunRequestDto {
                run_id: owner.key.run_id.clone(),
            },
        )
        .unwrap();
    assert_eq!(summary.state, StructureRunStateDto::Queued);
    assert_eq!(summary.run_id, owner.key.run_id);
    assert_eq!(summary.attempt_id, owner.attempt_id);
    assert_eq!(summary.activity_count, "0");
    assert!(!serde_json::to_string(&summary)
        .unwrap()
        .contains("PhysicalDrive"));
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_by_case(&fixture.case_id)
        .unwrap()
        .is_empty());
}

#[test]
fn submitted_input_tickets_reject_changed_acquisition_and_policy() {
    let fixture = Fixture::new();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Authorize original image")
        .unwrap();
    let created = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: vec![prepare_import_source_config_with_kind(
            iso_path().to_str().unwrap(),
            DataSourcePlatform::Linux,
            None,
            None,
        )
        .unwrap()],
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    let submission: StructureSubmission =
        serde_json::from_value(created.run.registration.request.payload).unwrap();
    let mut acquisition = submission.clone();
    let StructureInputRef::Intake { intake } = &mut acquisition.inputs[0] else {
        panic!("a new source must carry its authorized intake ticket");
    };
    intake.acquisition_id = AcquisitionId::new("changed-acquisition").unwrap();
    let mut policy = submission;
    policy.resource_policy.page_rows = 1;
    for (key, changed) in [
        ("changed-acquisition", acquisition),
        ("changed-policy", policy),
    ] {
        changed.validate().unwrap();
        let error = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &changed,
            key,
            Some(job.0.clone()),
        )
        .unwrap_err();
        assert!(matches!(&error, StructureRunServiceError::InvalidRequest));
        let response = transport::CommandError::from_typed_service_error(error);
        assert_eq!(response.code, "STRUCTURE_RUN");
        assert_eq!(response.category, "validation");
        let wire = serde_json::to_string(&response).unwrap();
        assert!(!wire.contains("sourcePath"));
        assert!(!wire.contains("public-medium"));
        assert!(StructureRunRepo::new(&fixture.connection)
            .find_by_client_key(&fixture.case_id.0, key)
            .unwrap()
            .is_none());
    }
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_by_case(&fixture.case_id)
        .unwrap()
        .is_empty());
}

pub(super) fn assert_public_bootstrap(
    fixture: &Fixture,
    owner: &RunOwner,
    submission: &StructureSubmission,
    capture: &SourceCaptureRef,
) {
    let StructureInputRef::Intake { intake } = &submission.inputs[0] else {
        panic!("the production import must execute its authorized bootstrap");
    };
    let active = active(fixture);
    let service = StructureRunQueryService::new();
    let input = service
        .get_input(
            &active,
            &StructureRunInputRequestDto {
                run_id: owner.key.run_id.clone(),
                attempt_id: owner.attempt_id.clone(),
                ticket_id: intake.ticket_id.clone(),
            },
        )
        .unwrap();
    let result: StructureBootstrapResult = serde_json::from_str(&input.result_json).unwrap();
    let StructureBootstrapResult::Observed { receipt } = result else {
        panic!("the actual input requires its metadata observation receipt");
    };
    assert_eq!(&receipt.capture, capture);
    assert_eq!(receipt.owner_id, owner.owner_id);
    assert_eq!(receipt.definition.input, *intake);
    assert_eq!(
        receipt.definition.request_sha256,
        submission.fingerprint().unwrap()
    );
    let page = service
        .list_activities(
            &active,
            &StructureRunPageRequestDto {
                run_id: owner.key.run_id.clone(),
                cursor: None,
                limit: 128,
                page_bytes: 4 * 1024 * 1024,
            },
        )
        .unwrap();
    assert!(page.next_cursor.is_none());
    assert!(page.entries.iter().any(|activity| {
        activity.work_key == input.work_key
            && activity.output_receipt.as_deref() == Some(receipt.id.as_str())
    }));
    for wire in [
        serde_json::to_string(&input).unwrap(),
        serde_json::to_string(&page).unwrap(),
    ] {
        assert!(!wire.contains("sourcePath"));
        assert!(!wire.contains("source_path"));
        assert!(!wire.contains("public-medium"));
    }
}

fn active(fixture: &Fixture) -> ActiveCase {
    ActiveCase::new(
        CaseRepo::new(&fixture.connection)
            .find_by_id(&fixture.case_id)
            .unwrap()
            .unwrap(),
        fixture.root.path().to_owned(),
        persistence_sqlite::open_existing_case_read_only(&fixture.root.path().join("app.db"))
            .unwrap(),
    )
}
