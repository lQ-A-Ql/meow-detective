use std::sync::atomic::AtomicBool;

use domain::structure::{canonical_identity, RunOwner, StructureInputRef};
use import_core::{
    import_analysis::ImportAnalysisMode, import_precheck::prepare_import_source_config_with_kind,
};
use persistence_sqlite::repositories::structure_run_input_repo::StructureRunInputRepo;
use structure_runtime::{
    structure_import_service::{submit_structure_import, StructureImportRequest},
    structure_run_service::{execute_structure_run, StructureRunExecution},
};

use super::*;

#[test]
fn incomplete_native_processing_allows_exact_source_retry_after_a_complete_catalog() {
    let fixture = Fixture::new();
    let path = fixture.root.path().join("partial-native-processing");
    std::fs::create_dir_all(path.join("var/log")).unwrap();
    std::fs::create_dir_all(path.join("home/analyst")).unwrap();
    std::fs::write(path.join("var/log/wtmp"), [0xff; 384]).unwrap();
    std::fs::write(path.join("home/analyst/.bash_history"), b"whoami\n").unwrap();
    let job = JobRepo::new(&fixture.connection)
        .create(&fixture.case_id.0, "Actual partial processing")
        .unwrap();
    let config = prepare_import_source_config_with_kind(
        path.to_str().unwrap(),
        domain::DataSourcePlatform::Linux,
        None,
        Some(domain::DataSourceKind::LogicalDirectory),
    )
    .unwrap();
    let run = submit_structure_import(StructureImportRequest {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        case_id: &fixture.case_id,
        job_id: &job,
        client_request_key: job.0.as_str(),
        sources: vec![config],
        evidence_set: None,
        max_import_workers: Some(1),
        max_analysis_workers: Some(1),
        analysis_mode: ImportAnalysisMode::MetadataOnly,
    })
    .unwrap();
    let previous = &run.run.registration.owner;
    let capabilities = StructureRunCapabilityPort::ordinary();
    let state = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: previous,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &capabilities,
    })
    .unwrap();
    assert_eq!(state, RunState::Partial);
    let incomplete: u64 = fixture.connection.query_row(
        "SELECT COUNT(*) FROM structure_run_activity_links AS link
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
            AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
            AND definition.run_id=link.run_id AND definition.work_key=link.work_key
         JOIN structure_run_activity_checkpoints AS checkpoint ON checkpoint.case_id=link.case_id
            AND checkpoint.run_id=link.run_id AND checkpoint.attempt_id=link.attempt_id
            AND checkpoint.work_key=link.work_key AND checkpoint.checkpoint_id=activity.output_receipt
         WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
            AND activity.state='succeeded'
            AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
            AND json_type(checkpoint.checkpoint_json,'$.processingComplete')='false'",
        rusqlite::params![previous.key.case_id,previous.key.run_id,previous.attempt_id],
        |row| row.get(0),
    ).unwrap();
    assert!(
        incomplete > 0,
        "actual case: {}; persisted processing: {:?}",
        fixture.root.path().display(),
        persisted_processing(&fixture, previous)
    );
    let submission: StructureSubmission =
        serde_json::from_value(run.run.registration.request.payload.clone()).unwrap();
    let StructureInputRef::Intake { intake } = &submission.inputs[0] else {
        unreachable!()
    };
    let observed = StructureRunInputRepo::new(&fixture.connection)
        .find(previous, &intake.ticket_id)
        .unwrap()
        .unwrap();
    let source_id =
        canonical_identity("source-capture-v1", observed.result.capture().unwrap()).unwrap();
    let next = RunOwner {
        key: previous.key.clone(),
        attempt_id: uuid::Uuid::new_v4().to_string(),
        owner_id: uuid::Uuid::new_v4().to_string(),
    };
    let selection = RunControlScope::Targets {
        target_ids: std::collections::BTreeSet::from([source_id]),
    };
    let controls = StructureRunControlRepo::new(&fixture.connection);
    assert!(
        controls
            .retry(
                previous,
                state,
                &next,
                &selection,
                "retry-partial-processing"
            )
            .unwrap()
            .created
    );
    assert_eq!(controls.snapshot(&next).unwrap().selection, Some(selection));
    let retried = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner: &next,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &capabilities,
    })
    .unwrap();
    assert_eq!(retried, RunState::Partial);
    let runs = StructureRunRepo::new(&fixture.connection);
    let targets = |owner: &RunOwner| {
        runs.list_targets(&owner.key, &owner.attempt_id, Default::default())
            .unwrap()
            .entries
    };
    let original = targets(previous);
    assert_eq!(original.len(), 1);
    assert_eq!(
        original[0].status,
        domain::structure::TargetStatus::Verified
    );
    assert!(targets(&next).is_empty());
    assert!(persisted_processing(&fixture, &next)
        .iter()
        .any(|row| row.0 == "process-artifacts"));
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&previous.key)
            .unwrap()
            .unwrap()
            .registration
            .job_id
            .as_deref(),
        Some(job.0.as_str())
    );
}

fn persisted_processing(
    fixture: &Fixture,
    owner: &RunOwner,
) -> Vec<(String, String, Option<String>)> {
    let mut statement = fixture
        .connection
        .prepare(
            "SELECT json_extract(definition.definition_json,'$.work.operationId'),
                activity.state,activity.failure_json
         FROM structure_run_activity_links AS link
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
            AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
            AND definition.run_id=link.run_id AND definition.work_key=link.work_key
         WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
            AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
         ORDER BY link.event_sequence",
        )
        .unwrap();
    let rows = statement
        .query_map(
            rusqlite::params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        )
        .unwrap();
    rows.collect::<Result<Vec<_>, _>>().unwrap()
}
