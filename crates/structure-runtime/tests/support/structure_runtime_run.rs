use domain::structure::{
    RunKey, RunOwner, RunRequestEnvelope, RunState, StructureRequest, StructureSubmission,
};
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseWriteSession;

pub fn registration(
    request: &StructureRequest,
    run_id: &str,
    attempt_id: &str,
    owner_id: &str,
) -> RunRegistration {
    let submission = StructureSubmission::from_registered(request).unwrap();
    RunRegistration {
        owner: RunOwner {
            key: RunKey {
                case_id: request.case_id.clone(),
                run_id: run_id.into(),
            },
            attempt_id: attempt_id.into(),
            owner_id: owner_id.into(),
        },
        client_request_key: format!("runtime:{run_id}"),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            submission.fingerprint().unwrap(),
            &serde_json::to_string(&submission).unwrap(),
        )
        .unwrap(),
        engine_version: "structure-runtime/3".into(),
        policy_version: "structure-production/1".into(),
        job_id: None,
    }
}

pub fn running(
    connection: &CaseWriteSession,
    request: &StructureRequest,
    run_id: &str,
    attempt_id: &str,
    owner_id: &str,
) -> RunOwner {
    let repository = StructureRunRepo::new(connection);
    let creation = repository
        .create(&registration(request, run_id, attempt_id, owner_id))
        .unwrap();
    assert!(creation.created);
    let owner = creation.run.registration.owner;
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    owner
}
