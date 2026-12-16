use std::{collections::BTreeSet, sync::atomic::AtomicBool};

use domain::structure::{ActivityState, BootstrapActivityDefinition, RunState};
use persistence_sqlite::repositories::RunActivityUpdate;
use persistence_sqlite::repositories::RunInputSourceReceipt;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::execute_structure_intake;
use structure_runtime::intake::load_structure_intake_definition;
use structure_runtime::intake::StructureIntakeExecution;
use structure_runtime::runs::STRUCTURE_ENGINE_VERSION;
use structure_runtime::runs::STRUCTURE_RUN_POLICY;

use super::active;
use super::activity_request;
use super::prepare;
use super::submission;
use super::Fixture;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunQueryService;

#[test]
fn bootstrap_snapshot_does_not_expose_input_result_after_its_event_high_water() {
    let mut fixture = Fixture::new();
    let submission = submission(&fixture, &["page-first", "page-second"]);
    prepare(&mut fixture, &submission);
    let owner = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "bootstrap-query-snapshot",
        None,
    )
    .unwrap()
    .run
    .registration
    .owner;
    let repository = StructureRunRepo::new(&fixture.connection);
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let definitions = ["ticket-page-first", "ticket-page-second"]
        .into_iter()
        .map(|ticket| {
            BootstrapActivityDefinition::new(
                load_structure_intake_definition(&fixture.connection, &fixture.case_id, ticket)
                    .unwrap(),
                STRUCTURE_ENGINE_VERSION,
                STRUCTURE_RUN_POLICY,
                BTreeSet::new(),
            )
            .unwrap()
        })
        .collect::<Vec<_>>();
    repository
        .register_bootstrap_activities(&owner, &definitions)
        .unwrap();
    let definition = &definitions[1];
    let key = definition.key().unwrap();
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        repository
            .transition_activity(
                &owner,
                RunActivityUpdate {
                    work_key: &key,
                    expected,
                    next,
                    receipt: None,
                    failure: None,
                },
            )
            .unwrap();
    }
    let active = active(&fixture);
    let service = StructureRunQueryService::new();
    let mut request = activity_request(&owner);
    request.limit = 1;
    let first = service
        .list_activities(
            &active,
            &request,
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    assert_eq!(first.entries.len(), 1);
    assert_eq!(first.entries[0].work_key, definitions[0].key().unwrap());
    request.cursor = Some(first.next_cursor.clone().unwrap());
    let result = execute_structure_intake(StructureIntakeExecution {
        connection: &mut fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        definition: &definition.bootstrap,
        owner_id: &owner.owner_id,
        cancel: &AtomicBool::new(false),
        deadline_unix_ms: None,
        validate_publication: None,
    })
    .unwrap();
    assert!(result.capture().is_some());
    let capture = result.capture().unwrap();
    let source = persistence_source::SourceReadSession::open_registered(
        &fixture.connection,
        fixture.root.path(),
        &domain::DataSourceId(capture.source.source_id.clone()),
    )
    .unwrap();
    let original_receipt = RunInputSourceReceipt {
        source_id: capture.source.source_id.clone(),
        receipt_json: persistence_source::repositories::SourceMetaRepo::new(&source)
            .read("structure-bootstrap:observation-receipt:v1")
            .unwrap()
            .unwrap(),
    };
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    writer
        .with_immediate_tx::<_, persistence_sqlite::DbError>(|transaction| {
            StructureRunRepo::new(&*transaction)
                .transition_activity_in_transaction(
                    &owner,
                    RunActivityUpdate {
                        work_key: &key,
                        expected: ActivityState::Running,
                        next: ActivityState::Succeeded,
                        receipt: Some(result.receipt_id().unwrap()),
                        failure: None,
                    },
                )
                .unwrap();
            StructureRunInputRepo::new(&*transaction)
                .insert_in_transaction(&owner, definition, &result, Some(&original_receipt))
                .unwrap();
            Ok(())
        })
        .unwrap();
    let historical = service
        .list_activities(
            &active,
            &request,
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    assert_eq!(historical.event_sequence, first.event_sequence);
    assert_eq!(historical.entries.len(), 1);
    let dto = &historical.entries[0];
    assert_eq!(dto.work_key, key);
    assert_eq!(dto.state, ActivityState::Running);
    assert!(dto.output_receipt.is_none());
    assert!(dto.result.is_none());
    assert!(dto.error.is_none());
    let current = service
        .list_activities(
            &active,
            &activity_request(&owner),
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    let current = current
        .entries
        .iter()
        .find(|entry| entry.work_key == key)
        .unwrap();
    assert_eq!(current.state, ActivityState::Succeeded);
    assert_eq!(current.output_receipt.as_deref(), result.receipt_id());
    assert_eq!(current.result, Some(result));
}
