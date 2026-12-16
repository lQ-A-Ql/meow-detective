#[path = "import_manifest_isolation.rs"]
mod imports;

pub use imports::Fixture;

use domain::{
    structure::{RunOwner, RunState},
    structure_query::{CancelRunRequest, RunScope},
};
use persistence_sqlite::{
    repositories::{JobRepo, StructureLifecycleRepo, StructureRunControlRepo, StructureRunRepo},
    CaseReadAccess, CaseWriteAccess,
};
use source_kernel::task_runtime::TaskManager;
use std::sync::Arc;
use structure_runtime::runs::StructureRunControlService;

#[derive(Clone, Copy, Debug)]
pub enum BadManifest {
    Conflict,
    Unwritable,
    MissingHandoff,
}

pub const BAD_MANIFESTS: [BadManifest; 3] = [
    BadManifest::Conflict,
    BadManifest::Unwritable,
    BadManifest::MissingHandoff,
];

pub fn blocked(fixture: &mut Fixture, fault: BadManifest) -> RunOwner {
    let owner = fixture.failed_collection(!matches!(fault, BadManifest::Unwritable));
    if matches!(fault, BadManifest::MissingHandoff) {
        let handoff = fixture.handoff(&owner);
        std::fs::remove_file(fixture.manifest_path(&handoff.import_set_id)).unwrap();
        persistence_sqlite::test_fixtures::corrupt_manifest_handoff(
            &fixture.connection,
            &owner.key,
            persistence_sqlite::test_fixtures::ManifestHandoffFault::Missing,
        )
        .unwrap();
    }
    let record = StructureRunRepo::new(&fixture.connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(record.state, RunState::Queued);
    assert_eq!(record.registration.owner, owner);
    assert!(StructureLifecycleRepo::new(&fixture.connection)
        .get_publication(&owner)
        .unwrap()
        .is_none());
    owner
}

pub fn request(owner: &RunOwner) -> CancelRunRequest {
    CancelRunRequest {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        scope: RunScope::Run,
    }
}

pub fn service(tasks: &Arc<TaskManager>) -> StructureRunControlService {
    StructureRunControlService::new(
        Arc::clone(tasks),
        Arc::new(app_services::import::StructureRunCapabilityPort::ordinary()),
    )
}

pub fn content_counts(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
) -> (u64, u64, u64) {
    (
        persistence_sqlite::test_fixtures::case_activity_count(connection, &owner.key.case_id)
            .unwrap(),
        persistence_sqlite::test_fixtures::receipt_count(connection).unwrap(),
        persistence_sqlite::test_fixtures::activity_definition_count(connection, &owner.key)
            .unwrap(),
    )
}

pub fn assert_cancelled(
    connection: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
    original_job: &domain::JobId,
    before_content: (u64, u64, u64),
) {
    let record = StructureRunRepo::new(connection)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(record.state, RunState::Cancelled);
    assert_eq!(record.registration.owner, *owner);
    assert_eq!(
        record.registration.job_id.as_deref(),
        Some(original_job.0.as_str())
    );
    assert_eq!(
        JobRepo::new(connection)
            .find_by_id(original_job)
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert_eq!(content_counts(connection, owner), before_content);
    assert!(StructureLifecycleRepo::new(connection)
        .get_publication(owner)
        .unwrap()
        .is_none());
    assert_eq!(
        StructureRunControlRepo::new(connection)
            .snapshot(owner)
            .unwrap()
            .cancellation,
        Some(persistence_sqlite::repositories::RunControlScope::Run)
    );
}

pub fn persist_cancellation(connection: &(impl CaseWriteAccess + ?Sized), owner: &RunOwner) {
    assert!(StructureRunControlRepo::new(connection)
        .cancel(
            owner,
            &persistence_sqlite::repositories::RunControlScope::Run
        )
        .unwrap());
}
