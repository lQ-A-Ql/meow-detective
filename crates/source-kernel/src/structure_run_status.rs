use domain::structure::RunReference;
use persistence_sqlite::repositories::structure_run_repo::RunRecord;

pub fn run_reference(record: &RunRecord) -> RunReference {
    let owner = &record.registration.owner;
    RunReference {
        case_id: owner.key.case_id.clone(),
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        state: record.state,
    }
}
