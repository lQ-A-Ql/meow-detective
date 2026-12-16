use persistence_sqlite::repositories::structure_intake_repo::StructureIntakeRepo;
use structure_runtime::structure_import_service::{
    submit_import_job, ImportJobRequest, StructureImportError,
};
use structure_runtime::structure_intake_service::StructureIntakeServiceError;

use super::*;

#[test]
fn an_import_job_authorizes_its_ticket_and_run_in_the_same_transaction() {
    let mut fixture = Fixture::new();
    let creation = submit_job(&mut fixture, "owned-import-transaction").unwrap();
    let submission: StructureSubmission =
        serde_json::from_value(creation.run.registration.request.payload).unwrap();
    let domain::structure::StructureInputRef::Intake { intake } = &submission.inputs[0] else {
        panic!("a new RAW input requires its authorized ticket");
    };
    let ticket = StructureIntakeRepo::new(&fixture.connection)
        .find(&fixture.case_id.0, &intake.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(ticket.input, *intake);
    assert_eq!(ticket.request_sha256, submission.fingerprint().unwrap());
    let counts = persistence_sqlite::test_fixtures::app_services::structure::import::authorized_import_counts(
        &fixture.connection,
    ).unwrap();
    assert_eq!(counts, (1, 1, 1, 1));
    assert!(!fixture.connection.in_transaction());
}

#[test]
fn a_rejected_import_run_preserves_atomic_job_and_ticket_creation() {
    let mut fixture = Fixture::new();
    assert!(submit_job(&mut fixture, &"a".repeat(513)).is_err());
    let counts = persistence_sqlite::test_fixtures::app_services::structure::import::authorized_import_counts(
        &fixture.connection,
    ).unwrap();
    assert_eq!(counts, (0, 0, 0, 0));
    assert!(!fixture.connection.in_transaction());
}

#[test]
fn public_import_submission_rejects_an_existing_caller_transaction() {
    let mut fixture = Fixture::new();
    persistence_sqlite::test_fixtures::runtime::with_active_case_transaction::<
        _,
        persistence_sqlite::DbError,
    >(&mut fixture.connection, |session| {
        let missing_job = domain::JobId("not-created".into());
        let error = submit_structure_import(StructureImportRequest {
            connection: session,
            case_root: fixture.root.path(),
            case_id: &fixture.case_id,
            job_id: &missing_job,
            client_request_key: "caller-transaction",
            sources: vec![],
            evidence_set: None,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
            analysis_mode: ImportAnalysisMode::MetadataOnly,
        })
        .unwrap_err();
        assert!(matches!(
            error,
            StructureImportError::Intake(StructureIntakeServiceError::ActiveTransaction)
        ));
        Ok(())
    })
    .unwrap();
}

fn submit_job(
    fixture: &mut Fixture,
    key: &str,
) -> Result<persistence_sqlite::repositories::structure_run_repo::RunCreation, StructureImportError>
{
    let bytes = b"actual RAW input authorized in the import job transaction";
    let source = fixture.root.path().join("transaction-source.raw");
    std::fs::write(&source, bytes).unwrap();
    let fingerprint = infrastructure::hashing::sha256_bytes(bytes);
    let config = prepare_import_source_config_with_kind(
        source.to_str().unwrap(),
        DataSourcePlatform::Linux,
        None,
        Some(DataSourceKind::Raw),
    )
    .unwrap();
    submit_import_job(ImportJobRequest {
        connection: &mut fixture.connection,
        root: fixture.root.path(),
        case_id: &fixture.case_id,
        request_key: key,
        input_sha256: &fingerprint,
        sources: vec![config],
        evidence_set: None,
        analysis_mode: ImportAnalysisMode::MetadataOnly,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
    })
}
