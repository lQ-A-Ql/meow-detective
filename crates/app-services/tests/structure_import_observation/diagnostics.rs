use super::{Fixture, RunCreation, StructureRunRepo};

pub(super) fn execution_failed(
    fixture: &Fixture,
    run: &RunCreation,
    error: structure_runtime::structure_run_service::StructureRunServiceError,
) -> ! {
    let owner = &run.run.registration.owner;
    let repository = StructureRunRepo::new(&fixture.connection);
    let persisted = repository.get(&owner.key);
    let activities = repository
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            persistence_sqlite::repositories::structure_run_repo::RunPageRequest::default(),
        )
        .map(|page| {
            page.entries
                .into_iter()
                .map(|entry| {
                    let definition = entry.registration.definition;
                    let activity = entry.registration.activity;
                    serde_json::json!({
                        "adapter": definition.pointer("/work/adapterId"),
                        "operation": definition.pointer("/work/operationId"),
                        "state": activity.state,
                        "failure": activity.failure,
                        "receipt": activity.output_receipt,
                        "capture": definition.pointer("/parameters/capture"),
                        "target": definition.pointer("/subject/selector"),
                        "requestedCoverage": definition.get("requestedCoverage"),
                        "input": definition.pointer("/parameters/input"),
                    })
                })
                .collect::<Vec<_>>()
        });
    panic!(
        "{error:?}; case: {}; persisted run: {persisted:?}; persisted activities: {activities:?}",
        fixture.root.path().display()
    );
}
