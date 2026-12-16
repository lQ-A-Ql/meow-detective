use domain::structure::{
    InputCaptureBinding, StructureImportAnalysisMode, StructureImportOptions,
    StructureImportSetMember, StructureSourceImportOptions, VersionBoundary,
};
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunServiceError;

use super::*;

#[test]
fn e01_start_segment_admission_uses_existing_naming_rules() {
    let mut fixture = Fixture::new();
    let first = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    for extension in ["E02", "e99", "E100", "EAA", "Ex01"] {
        let path = fixture.root.path().join(format!("secondary.{extension}"));
        std::fs::copy(&first, &path).unwrap();
        let input = fixture.input();
        let submission = fixture.submission(std::slice::from_ref(&input));
        assert!(matches!(
            prepare_structure_intake(PrepareStructureIntake {
                connection: &mut fixture.connection,
                active_case_id: &fixture.case_id,
                submission: &submission,
                input: &input,
                source_kind: StructureBootstrapSourceKind::E01File,
                source_path: &path,
            }),
            Err(StructureIntakeServiceError::InvalidAuthorization)
        ));
        assert!(StructureIntakeRepo::new(&fixture.connection)
            .find(&input.case_id, &input.ticket_id)
            .unwrap()
            .is_none());
        assert!(DataSourceRepo::new(&fixture.connection)
            .find_storage(&DataSourceId(input.source_id.clone()))
            .unwrap()
            .is_none());
    }
    for extension in ["E01", "ewf"] {
        let path = fixture.root.path().join(format!("primary.{extension}"));
        std::fs::copy(&first, &path).unwrap();
        let input = fixture.input();
        let definition = fixture.prepare(
            &fixture.submission(std::slice::from_ref(&input)),
            &input,
            StructureBootstrapSourceKind::E01File,
            &path,
        );
        assert_eq!(
            definition.source_kind,
            StructureBootstrapSourceKind::E01File
        );
    }
}

#[test]
fn intake_replay_uses_the_same_run_after_input_order_and_duplicates_are_normalized() {
    let mut fixture = Fixture::new();
    let first = fixture.input();
    let second = fixture.input();
    let submission = fixture.submission(&[first.clone(), second.clone()]);
    for (input, name) in [(&first, "first"), (&second, "second")] {
        let path = fixture.raw(name, name.as_bytes());
        fixture.prepare(
            &submission,
            input,
            StructureBootstrapSourceKind::RawFile,
            &path,
        );
    }
    let created = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "intake-replay",
        None,
    )
    .unwrap();
    let mut reordered = submission.clone();
    reordered.inputs.reverse();
    reordered.inputs.push(submission.inputs[0].clone());
    let replay = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &reordered,
        "intake-replay",
        None,
    )
    .unwrap();
    assert!(created.created);
    assert!(!replay.created);
    assert_eq!(replay.run, created.run);
    let reopened =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    let replay = submit_structure_run(
        &reopened,
        &fixture.case_id,
        &reordered,
        "intake-replay",
        None,
    )
    .unwrap();
    assert!(!replay.created);
    assert_eq!(replay.run, created.run);
}

#[test]
fn changed_intake_input_or_policy_requires_a_new_run_identity() {
    let mut fixture = Fixture::new();
    let first = fixture.input();
    let path = fixture.raw("identity", b"original request identity");
    let submission = fixture.submission(std::slice::from_ref(&first));
    fixture.prepare(
        &submission,
        &first,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let original = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "original-intake-key",
        None,
    )
    .unwrap();
    for (key, policy_change) in [("changed-input", false), ("changed-policy", true)] {
        let mut changed = submission.clone();
        if policy_change {
            changed.resource_policy.cpu += 1;
        } else {
            changed.inputs = vec![StructureInputRef::Intake {
                intake: fixture.input(),
            }];
        }
        assert_ne!(
            submission.fingerprint().unwrap(),
            changed.fingerprint().unwrap()
        );
        assert!(matches!(
            submit_structure_run(
                &fixture.connection,
                &fixture.case_id,
                &changed,
                "original-intake-key",
                None,
            ),
            Err(StructureRunServiceError::Storage(RunRepoError::Conflict(
                "client_request_key"
            )))
        ));
        let input = fixture.input();
        changed.inputs = vec![StructureInputRef::Intake {
            intake: input.clone(),
        }];
        fixture.prepare(
            &changed,
            &input,
            StructureBootstrapSourceKind::RawFile,
            &path,
        );
        let created =
            submit_structure_run(&fixture.connection, &fixture.case_id, &changed, key, None)
                .unwrap();
        assert!(created.created);
        assert_ne!(created.run.key(), original.run.key());
        assert_ne!(
            created.run.registration.request.request_sha256,
            original.run.registration.request.request_sha256
        );
    }
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .find_by_client_key(&fixture.case_id.0, "original-intake-key")
            .unwrap()
            .unwrap(),
        original.run
    );
}

#[test]
fn intake_authorization_preserves_exact_and_historical_selection_in_run_requests() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("selection", b"selection-bound bytes");
    let boundary = VersionBoundary::new(
        "registered-source".into(),
        "source-revision".into(),
        "1".into(),
        "a".repeat(64),
    )
    .unwrap();
    for (key, selection) in [
        ("current", VersionSelection::Current),
        (
            "exact",
            VersionSelection::Exact {
                view_id: "selected-view".into(),
            },
        ),
        ("historical", VersionSelection::Historical { boundary }),
    ] {
        let input = fixture.input();
        let mut submission = fixture.submission(std::slice::from_ref(&input));
        submission.version_selection = selection.clone();
        let definition = fixture.prepare(
            &submission,
            &input,
            StructureBootstrapSourceKind::RawFile,
            &path,
        );
        let run = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            key,
            None,
        )
        .unwrap();
        let stored: StructureSubmission =
            serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
        assert_eq!(stored.version_selection, selection);
        assert_eq!(stored.fingerprint().unwrap(), definition.request_sha256);
        assert_eq!(
            run.run.registration.request.request_sha256,
            definition.request_sha256
        );
        let observed = receipt(
            execute_structure_intake(fixture.execution(&definition, key, &AtomicBool::new(false)))
                .unwrap(),
        );
        let request = stored
            .bind_captures(&[InputCaptureBinding {
                ticket_id: input.ticket_id.clone(),
                capture: observed.capture,
            }])
            .unwrap();
        assert_eq!(request.version_selection, selection);
        let mut changed = submission.clone();
        changed.version_selection = VersionSelection::Exact {
            view_id: "another-view".into(),
        };
        assert!(matches!(
            prepare_structure_intake(PrepareStructureIntake {
                connection: &mut fixture.connection,
                active_case_id: &fixture.case_id,
                submission: &changed,
                input: &input,
                source_kind: StructureBootstrapSourceKind::RawFile,
                source_path: &path,
            }),
            Err(StructureIntakeServiceError::InvalidAuthorization)
        ));
    }
}

#[test]
fn intake_authorization_rejects_cross_case_and_cross_set_rebinding() {
    let mut fixture = Fixture::new();
    let path = fixture.raw("set-bound", b"authorized set member");
    let input = fixture.input();
    let mut submission = fixture.submission(std::slice::from_ref(&input));
    submission.import_options = Some(StructureImportOptions {
        sources: vec![StructureSourceImportOptions {
            source_id: input.source_id.clone(),
            source_kind: DataSourceKind::Raw,
            platform: domain::DataSourcePlatform::Linux,
            profile: None,
            import_set: Some(StructureImportSetMember {
                id: "authorized-set".into(),
                index: 0,
                count: 1,
            }),
        }],
        analysis_mode: StructureImportAnalysisMode::MetadataOnly,
        max_import_workers: None,
        max_analysis_workers: None,
    });
    let definition = fixture.prepare(
        &submission,
        &input,
        StructureBootstrapSourceKind::RawFile,
        &path,
    );
    let mut changed_set = submission.clone();
    changed_set.import_options.as_mut().unwrap().sources[0]
        .import_set
        .as_mut()
        .unwrap()
        .id = "another-set".into();
    assert!(matches!(
        prepare_structure_intake(PrepareStructureIntake {
            connection: &mut fixture.connection,
            active_case_id: &fixture.case_id,
            submission: &changed_set,
            input: &input,
            source_kind: StructureBootstrapSourceKind::RawFile,
            source_path: &path,
        }),
        Err(StructureIntakeServiceError::InvalidAuthorization)
    ));
    let mut foreign = input.clone();
    foreign.case_id = "another-case".into();
    let mut foreign_submission = submission;
    foreign_submission.case_id = foreign.case_id.clone();
    foreign_submission.inputs = vec![StructureInputRef::Intake {
        intake: foreign.clone(),
    }];
    assert!(matches!(
        prepare_structure_intake(PrepareStructureIntake {
            connection: &mut fixture.connection,
            active_case_id: &fixture.case_id,
            submission: &foreign_submission,
            input: &foreign,
            source_kind: StructureBootstrapSourceKind::RawFile,
            source_path: &path,
        }),
        Err(StructureIntakeServiceError::CaseMismatch)
    ));
    assert_eq!(
        load_structure_intake_definition(&fixture.connection, &fixture.case_id, &input.ticket_id)
            .unwrap(),
        definition
    );
}

#[test]
fn identical_native_images_keep_acquisitions_and_reject_unrequested_capture_supplementation() {
    let mut fixture = Fixture::new();
    let original = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../testdata/fixtures/public-small/e01/tiny.E01");
    let first = fixture.input();
    let second = fixture.input();
    let submission = fixture.submission(&[first.clone(), second.clone()]);
    let mut bindings = Vec::new();
    for (input, name) in [(&first, "clone-a.E01"), (&second, "clone-b.E01")] {
        let path = fixture.root.path().join(name);
        std::fs::copy(&original, &path).unwrap();
        let definition = fixture.prepare(
            &submission,
            input,
            StructureBootstrapSourceKind::E01File,
            &path,
        );
        let observed = receipt(
            execute_structure_intake(fixture.execution(&definition, name, &AtomicBool::new(false)))
                .unwrap(),
        );
        assert_eq!(observed.capture.acquisition_id, input.acquisition_id);
        bindings.push(InputCaptureBinding {
            ticket_id: input.ticket_id.clone(),
            capture: observed.capture,
        });
    }
    let request = submission.bind_captures(&bindings).unwrap();
    assert_eq!(request.source_scope.len(), 2);
    assert_ne!(
        request.source_scope[0].acquisition_id,
        request.source_scope[1].acquisition_id
    );
    let selected = fixture.submission(std::slice::from_ref(&first));
    assert!(selected.bind_captures(&bindings).is_err());
    let mut replaced = bindings[0].clone();
    replaced.capture = bindings[1].capture.clone();
    assert!(selected.bind_captures(&[replaced]).is_err());
    assert_eq!(
        selected.bind_captures(&bindings[..1]).unwrap().source_scope,
        vec![bindings[0].capture.clone()]
    );
}
