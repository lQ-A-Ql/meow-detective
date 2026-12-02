use domain::structure::RunState;
use persistence_sqlite::repositories::structure_run_repo::RunRecord;
use transport::dto::{StructureRunStateDto, StructureRunSubmissionResultDto};

pub fn run_reference(record: &RunRecord) -> StructureRunSubmissionResultDto {
    let owner = &record.registration.owner;
    StructureRunSubmissionResultDto {
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        state: run_state(record.state),
    }
}

pub fn run_state(state: RunState) -> StructureRunStateDto {
    match state {
        RunState::Queued => StructureRunStateDto::Queued,
        RunState::Running => StructureRunStateDto::Running,
        RunState::Succeeded => StructureRunStateDto::Succeeded,
        RunState::Partial => StructureRunStateDto::Partial,
        RunState::Failed => StructureRunStateDto::Failed,
        RunState::Cancelled => StructureRunStateDto::Cancelled,
        RunState::Interrupted => StructureRunStateDto::Interrupted,
    }
}
