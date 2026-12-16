use domain::structure::{
    ActivityState, BootstrapActivityDefinition, RunKey, RunOwner, RunRequestEnvelope, RunState,
    StructureBootstrapObservationReceipt,
};
use persistence_sqlite::repositories::{
    structure_run_input_repo::{
        RunInputSourceReceipt, StructureRunInputError, StructureRunInputRepo,
    },
    structure_run_repo::{RunActivityUpdate, RunRegistration, StructureRunRepo},
};

use super::*;

fn register_run(
    fixture: &Fixture,
    definition: &StructureBootstrapDefinition,
) -> (RunOwner, BootstrapActivityDefinition) {
    let owner = RunOwner {
        key: RunKey {
            case_id: fixture.case.0.clone(),
            run_id: uuid::Uuid::new_v4().to_string(),
        },
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: "current-run-owner".into(),
    };
    let submission = fixture.submissions.borrow()[&definition.input.ticket_id].clone();
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.create(&RunRegistration {
        owner: owner.clone(),
        client_request_key: uuid::Uuid::new_v4().to_string(),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            submission.fingerprint().unwrap(),
            &serde_json::to_string(&submission).unwrap(),
        )
        .unwrap(),
        engine_version: "native-bootstrap-test-v1".into(),
        policy_version: "native-bootstrap-test-v1".into(),
        job_id: Some(
            persistence_sqlite::repositories::job_repo::JobRepo::new(&fixture.connection)
                .create(&fixture.case.0, "Native observation run input")
                .unwrap()
                .0,
        ),
    })
    .unwrap();
    runs.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let activity = BootstrapActivityDefinition::new(
        definition.clone(),
        "native-bootstrap-test-v1",
        "native-bootstrap-test-v1",
        BTreeSet::new(),
    )
    .unwrap();
    runs.register_bootstrap_activities(&owner, std::slice::from_ref(&activity))
        .unwrap();
    let work_key = activity.key().unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        runs.transition_activity(
            &owner,
            RunActivityUpdate {
                work_key: &work_key,
                expected,
                next,
                receipt: None,
                failure: None,
            },
        )
        .unwrap();
    }
    (owner, activity)
}

fn record(
    fixture: &mut Fixture,
    owner: &RunOwner,
    activity: &BootstrapActivityDefinition,
    result: &StructureBootstrapResult,
) -> Result<bool, StructureRunInputError> {
    let original_receipt = original_source_receipt(fixture, result)?;
    fixture.connection.with_immediate_tx(|transaction| {
        StructureRunRepo::new(transaction)
            .transition_activity_in_transaction(
                owner,
                RunActivityUpdate {
                    work_key: &activity.key().unwrap(),
                    expected: ActivityState::Running,
                    next: ActivityState::Succeeded,
                    receipt: result.receipt_id(),
                    failure: None,
                },
            )
            .unwrap();
        StructureRunInputRepo::new(transaction).insert_in_transaction(
            owner,
            activity,
            result,
            original_receipt.as_ref(),
        )
    })
}

fn original_source_receipt(
    fixture: &Fixture,
    result: &StructureBootstrapResult,
) -> Result<Option<RunInputSourceReceipt>, StructureRunInputError> {
    let (source_id, key) = match result {
        StructureBootstrapResult::Frozen { receipt } => (
            &receipt.capture.source.source_id,
            "structure-bootstrap:receipt:v1",
        ),
        StructureBootstrapResult::Observed { receipt } => (
            &receipt.capture.source.source_id,
            "structure-bootstrap:observation-receipt:v1",
        ),
        StructureBootstrapResult::Failed { .. } => return Ok(None),
    };
    let source = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &domain::DataSourceId(source_id.clone()),
    )?;
    if source.source_id()?.as_deref() != Some(source_id.as_str()) {
        return Err(StructureRunInputError::Authorization);
    }
    let receipt_json =
        persistence_source::repositories::source_meta_repo::SourceMetaRepo::new(&source)
            .read(key)?
            .ok_or(StructureRunInputError::StaleCapture)?;
    Ok(Some(RunInputSourceReceipt {
        source_id: source_id.clone(),
        receipt_json,
    }))
}

#[test]
fn actual_observation_preserves_producer_and_historical_revision_in_run_input_storage() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("run-input-source");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("original.txt"), b"native run input source").unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let (result, _) = fixture.complete(&definition);
    let (owner, activity) = register_run(&fixture, &definition);
    let controls =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            &fixture.connection,
        );
    assert!(controls.bootstrap_aliases(&owner).unwrap().is_empty());
    assert!(record(&mut fixture, &owner, &activity, &result).unwrap());
    let controls =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            &fixture.connection,
        );
    let aliases = std::collections::BTreeMap::from([(
        activity.input_subject_id.clone(),
        domain::structure::canonical_identity("source-capture-v1", result.capture().unwrap())
            .unwrap(),
    )]);
    assert_eq!(controls.bootstrap_aliases(&owner).unwrap(), aliases);
    let repo = StructureRunInputRepo::new(&fixture.connection);
    let stored = repo
        .find(&owner, &definition.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(stored.result, result);
    assert_eq!(stored.intake_owner_id, "native-observation-owner");
    assert_eq!(stored.owner.owner_id, "current-run-owner");
    let stats = repo.current_attempt_statistics(&owner).unwrap();
    assert_eq!(
        (
            stats.registered,
            stats.frozen,
            stats.observed,
            stats.failed,
            stats.unrecorded
        ),
        (1, 0, 1, 0, 0)
    );
    let capture = result.capture().unwrap();
    let (_, mut content) = SourceRevisionRepo::new(&fixture.connection)
        .current(&fixture.case.0, &definition.input.source_id)
        .unwrap();
    content.acquisition_id = AcquisitionId::new("later-native-acquisition").unwrap();
    SourceRevisionRepo::new(&fixture.connection)
        .bind(&fixture.case.0, &definition.input.source_id, &content, true)
        .unwrap();
    std::fs::remove_file(path.join("original.txt")).unwrap();
    std::fs::remove_dir(path).unwrap();
    let reopened = CaseWriteSession::open_existing(&fixture.root.path().join("app.db")).unwrap();
    let historical = StructureRunInputRepo::new(&reopened)
        .find(&owner, &definition.input.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(historical.result.capture(), Some(capture));
    assert_eq!(historical.result, result);
    assert_eq!(
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            &reopened,
        )
        .bootstrap_aliases(&owner)
        .unwrap(),
        aliases
    );
}

#[test]
fn recomputed_observation_cannot_replace_the_original_native_revision_and_receipt() {
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("altered-run-input");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("original.txt"), b"real catalog bytes").unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let (original, _) = fixture.complete(&definition);
    let StructureBootstrapResult::Observed { receipt } = &original else {
        unreachable!()
    };
    let mut content = receipt.content.clone();
    content.logical_size += 1;
    let changed = StructureBootstrapResult::Observed {
        receipt: Box::new(
            StructureBootstrapObservationReceipt::new(
                definition.clone(),
                receipt.capture.clone(),
                receipt.owner_id.clone(),
                content,
            )
            .unwrap(),
        ),
    };
    let (owner, activity) = register_run(&fixture, &definition);
    assert!(matches!(
        record(&mut fixture, &owner, &activity, &changed),
        Err(StructureRunInputError::StaleCapture)
    ));
    assert!(StructureRunInputRepo::new(&fixture.connection)
        .find(&owner, &definition.input.ticket_id)
        .unwrap()
        .is_none());
    assert!(record(&mut fixture, &owner, &activity, &original).unwrap());
}

#[test]
fn observed_intake_retry_selection_accepts_only_its_actual_capture_alias_for_cancellation() {
    use persistence_sqlite::repositories::structure_run_control_repo::{
        RunControlScope, StructureRunControlRepo,
    };
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("selected-native-source");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("original.txt"), b"actual selected native input").unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let (observed, _) = fixture.complete(&definition);
    let (previous, activity) = register_run(&fixture, &definition);
    record(&mut fixture, &previous, &activity, &observed).unwrap();
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&previous, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: previous.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    let input_id = activity.input_subject_id.clone();
    let source_id =
        domain::structure::canonical_identity("source-capture-v1", observed.capture().unwrap())
            .unwrap();
    let controls = StructureRunControlRepo::new(&fixture.connection);
    let aliases = std::collections::BTreeMap::from([(input_id.clone(), source_id.clone())]);
    assert_eq!(controls.bootstrap_aliases(&previous).unwrap(), aliases);
    let selection = RunControlScope::Targets {
        target_ids: BTreeSet::from([input_id]),
    };
    controls
        .retry(
            &previous,
            RunState::Interrupted,
            &next,
            &selection,
            "select-observed-intake",
        )
        .unwrap();
    assert_eq!(controls.bootstrap_aliases(&next).unwrap(), aliases);
    assert!(matches!(
        controls.bootstrap_aliases(&previous),
        Err(
            persistence_sqlite::repositories::structure_run_control_repo::RunControlError::LostOwner
        )
    ));
    let cancellation = RunControlScope::Targets {
        target_ids: BTreeSet::from([source_id]),
    };
    controls
        .validate_request_scope(&next, &cancellation)
        .unwrap();
    assert!(controls.cancel(&next, &cancellation).unwrap());
    let snapshot = controls.snapshot(&next).unwrap();
    assert_eq!(snapshot.selection, Some(selection));
    assert_eq!(snapshot.cancellation, Some(cancellation));
    assert_eq!(snapshot.retry_from, Some(previous));
}

#[test]
fn an_input_selection_keeps_its_fixed_root_when_bootstrap_later_records_the_actual_capture() {
    use persistence_sqlite::repositories::structure_run_control_repo::{
        RunAttemptSelection, RunControlScope, StructureRunControlRepo,
    };
    let mut fixture = Fixture::new();
    let path = fixture.root.path().join("late-selected-native-source");
    std::fs::create_dir(&path).unwrap();
    std::fs::write(path.join("original.txt"), b"actual late selected input").unwrap();
    let definition = fixture.prepare(
        &path,
        StructureBootstrapSourceKind::LogicalDirectory,
        DataSourcePlatform::Linux,
    );
    let (observed, _) = fixture.complete(&definition);
    let (previous, activity) = register_run(&fixture, &definition);
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&previous, RunState::Running, RunState::Interrupted)
        .unwrap();
    let owner = RunOwner {
        key: previous.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    let controls = StructureRunControlRepo::new(&fixture.connection);
    let target_ids = BTreeSet::from([activity.input_subject_id.clone()]);
    controls
        .retry(
            &previous,
            RunState::Interrupted,
            &owner,
            &RunControlScope::Targets {
                target_ids: target_ids.clone(),
            },
            "late-selected-input",
        )
        .unwrap();
    assert!(controls.bootstrap_aliases(&owner).unwrap().is_empty());
    let mut selection = RunAttemptSelection {
        target_ids,
        work_keys: BTreeSet::new(),
        input_source_ids: BTreeSet::from([definition.input.source_id.clone()]),
    };
    controls
        .record_attempt_selection(&owner, &selection)
        .unwrap();
    runs.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    runs.register_bootstrap_activities(&owner, std::slice::from_ref(&activity))
        .unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        runs.transition_activity(
            &owner,
            RunActivityUpdate {
                work_key: &activity.key().unwrap(),
                expected,
                next,
                receipt: None,
                failure: None,
            },
        )
        .unwrap();
    }
    record(&mut fixture, &owner, &activity, &observed).unwrap();
    let controls = StructureRunControlRepo::new(&fixture.connection);
    assert_eq!(controls.bootstrap_aliases(&owner).unwrap().len(), 1);
    selection.work_keys.insert(activity.key().unwrap());
    assert!(controls
        .record_attempt_selection(&owner, &selection)
        .unwrap());
    assert_eq!(controls.attempt_selection(&owner).unwrap(), Some(selection));
}
