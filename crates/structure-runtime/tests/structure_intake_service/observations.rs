use domain::{
    structure::{
        SourceCaptureRef, SourceRevisionRef, StructureImportAnalysisMode, StructureImportOptions,
        StructureSourceImportOptions,
    },
    DataSourceKind, DataSourcePlatform,
};
use structure_runtime::intake::begin_structure_intake_observation;
use structure_runtime::intake::complete_structure_intake_observation;
use structure_runtime::intake::fail_structure_intake_observation;

use super::*;

#[test]
fn directory_observation_registers_authorized_platform_and_profile_without_byte_digests() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("logical-evidence");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("evidence.txt"), b"original logical bytes").unwrap();
    let input = fixture.input();
    let mut submission = fixture.submission(std::slice::from_ref(&input));
    submission.import_options = Some(StructureImportOptions {
        sources: vec![StructureSourceImportOptions {
            source_id: input.source_id.clone(),
            source_kind: DataSourceKind::LogicalDirectory,
            platform: DataSourcePlatform::Windows,
            profile: Some("windows-system".into()),
            import_set: None,
        }],
        analysis_mode: StructureImportAnalysisMode::MetadataOnly,
        max_import_workers: None,
        max_analysis_workers: None,
    });
    let definition = fixture.prepare(
        &submission,
        &input,
        StructureBootstrapSourceKind::LogicalDirectory,
        &path,
    );
    let cancel = AtomicBool::new(false);
    let observed = begin_structure_intake_observation(fixture.execution(
        &definition,
        "directory-owner",
        &cancel,
    ))
    .unwrap();
    assert_eq!(observed.source().kind, DataSourceKind::LogicalDirectory);
    assert_eq!(observed.source().source_path, path.canonicalize().unwrap());
    assert_eq!(observed.source().provenance.evidence_size, None);
    assert_eq!(observed.acquisition_id(), &input.acquisition_id);
    let storage = DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId(input.source_id.clone()))
        .unwrap()
        .unwrap();
    assert_eq!(storage.platform, "windows");
    assert_eq!(storage.profile.as_deref(), Some("windows-system"));
    assert_eq!(storage.import_state, "pending");
    assert!(SourceRevisionRepo::new(&fixture.connection)
        .current(&input.case_id, &input.source_id)
        .is_err());
    let stored = StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .unwrap();
    let locator: serde_json::Value = serde_json::from_str(&stored.locator_json).unwrap();
    assert_eq!(locator["sourceOptions"]["platform"], "windows");
    assert_eq!(
        locator["definition"]["requestSha256"],
        submission.fingerprint().unwrap()
    );
    let unauthorized = SourceCaptureRef::new(
        SourceRevisionRef {
            case_id: "another-case".into(),
            source_id: input.source_id,
            revision: 1,
        },
        input.acquisition_id,
    )
    .unwrap();
    assert!(matches!(
        complete_structure_intake_observation(
            fixture.execution(&definition, "directory-owner", &cancel),
            observed,
            &unauthorized,
        ),
        Err(StructureIntakeServiceError::InvalidAuthorization)
    ));
}

#[test]
fn ordinary_raw_authorization_uses_observed_metadata_without_contents_digest() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("ordinary-raw", b"range input");
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let result = receipt(
        execute_structure_intake(fixture.execution(
            &definition,
            "ordinary-owner",
            &AtomicBool::new(false),
        ))
        .unwrap(),
    );
    assert_metadata_only_content(&result.content);
    assert_eq!(result.content.logical_size, 11);
    assert_eq!(result.owner_id, "ordinary-owner");
    let storage = DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId(input.source_id))
        .unwrap()
        .unwrap();
    assert_eq!(storage.platform, "unknown");
    assert!(storage.profile.is_none());
}

#[test]
fn source_options_of_another_kind_cannot_authorize_a_directory() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("logical-kind");
    std::fs::create_dir(&path).unwrap();
    let input = fixture.input();
    let mut submission = fixture.submission(std::slice::from_ref(&input));
    submission.import_options = Some(StructureImportOptions {
        sources: vec![StructureSourceImportOptions {
            source_id: input.source_id.clone(),
            source_kind: DataSourceKind::Raw,
            platform: DataSourcePlatform::Linux,
            profile: None,
            import_set: None,
        }],
        analysis_mode: StructureImportAnalysisMode::MetadataOnly,
        max_import_workers: None,
        max_analysis_workers: None,
    });
    assert!(matches!(
        prepare_structure_intake(PrepareStructureIntake {
            connection: &mut fixture.connection,
            active_case_id: &fixture.case_id,
            submission: &submission,
            input: &input,
            source_kind: StructureBootstrapSourceKind::LogicalDirectory,
            source_path: &path,
        }),
        Err(StructureIntakeServiceError::InvalidAuthorization)
    ));
}

#[test]
fn cancelled_native_observation_records_the_actual_producer_without_registering_source_bytes() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("logical-cancelled");
    std::fs::create_dir(&path).unwrap();
    let input = fixture.input();
    let definition = fixture.prepare(
        &fixture.submission(std::slice::from_ref(&input)),
        &input,
        StructureBootstrapSourceKind::LogicalDirectory,
        &path,
    );
    let cancel = AtomicBool::new(true);
    assert!(matches!(
        begin_structure_intake_observation(fixture.execution(
            &definition,
            "observe-owner",
            &cancel
        )),
        Err(StructureIntakeServiceError::Input(
            TargetFailure::Cancelled { .. }
        ))
    ));
    let result = fail_structure_intake_observation(
        fixture.execution(&definition, "observe-owner", &cancel),
        TargetFailure::Cancelled {
            scope: CancellationScope::Source,
        },
    )
    .unwrap();
    assert!(result.capture().is_none());
    assert!(result.receipt_id().is_none());
    assert!(result.producer_owner_id().is_none());
    assert!(result.failure().is_some());
    assert!(DataSourceRepo::new(&fixture.connection)
        .find_storage(&DataSourceId(input.source_id.clone()))
        .unwrap()
        .is_none());
    assert_eq!(
        load_structure_intake_result(
            &mut fixture.connection,
            fixture.root.path(),
            &fixture.case_id,
            &definition,
        )
        .unwrap(),
        Some(result),
    );
}

#[test]
fn an_unregistered_nested_range_cannot_issue_an_authorization() {
    let mut fixture = Fixture::new();
    let input = fixture.input();
    let submission = fixture.submission(std::slice::from_ref(&input));
    assert!(prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &input,
        source_kind: StructureBootstrapSourceKind::NestedRange,
        source_path: Path::new("unregistered-nested-range"),
    })
    .is_err());
    assert!(StructureIntakeRepo::new(&fixture.connection)
        .find(&input.case_id, &input.ticket_id)
        .unwrap()
        .is_none());
}
