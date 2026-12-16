mod observation;
mod scope;

use domain::structure_query::{RunSignal, RunSignalScope};
use domain::{structure::RunOwner, CaseId};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseReadAccess;

pub use observation::observe_structure_run;

#[derive(Debug, thiserror::Error)]
pub enum StructureRunEventError {
    #[error("run notification belongs to another case or attempt")]
    Ownership,
    #[error("stored run notification scope is invalid")]
    InvalidScope,
    #[error(transparent)]
    Repository(#[from] RunRepoError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
}

pub struct StructureRunEventPage {
    pub signals: Vec<RunSignal>,
    pub last_sequence: u64,
    pub high_water: u64,
    pub has_more: bool,
}

pub fn read_structure_run_event_page(
    connection: &(impl CaseReadAccess + ?Sized),
    active_case: &CaseId,
    owner: &RunOwner,
    after: u64,
) -> Result<StructureRunEventPage, StructureRunEventError> {
    if owner.key.case_id != active_case.0 {
        return Err(StructureRunEventError::Ownership);
    }
    connection.read().with_read_snapshot(|transaction| {
        let repository = StructureRunRepo::new(&transaction);
        let run = repository.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
        if run.registration.owner != *owner {
            return Err(StructureRunEventError::Ownership);
        }
        let page = repository.list_events(
            &owner.key,
            RunPageRequest::events_after(&owner.key, after, run.event_sequence),
        )?;
        let mut last_sequence = after;
        let mut signals = Vec::with_capacity(page.entries.len());
        for record in page.entries {
            last_sequence = record.sequence;
            if record.attempt_id != owner.attempt_id {
                continue;
            }
            let scope = scope::project(&repository, owner, &record.event)?;
            let signal = RunSignal {
                case_id: active_case.0.clone(),
                run_id: owner.key.run_id.clone(),
                attempt_id: record.attempt_id,
                attempt_number: run.attempt_number,
                sequence: record.sequence,
                scope,
            };
            signal
                .validate()
                .map_err(|_| StructureRunEventError::InvalidScope)?;
            signals.push(signal);
        }
        Ok(StructureRunEventPage {
            signals,
            last_sequence,
            high_water: page.high_water,
            has_more: page.next_cursor.is_some(),
        })
    })
}

pub fn structure_run_snapshot_signal(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    active_case: &CaseId,
    owner: &RunOwner,
) -> Result<RunSignal, StructureRunEventError> {
    if owner.key.case_id != active_case.0 {
        return Err(StructureRunEventError::Ownership);
    }
    let run = StructureRunRepo::new(connection)
        .get(&owner.key)?
        .filter(|run| run.registration.owner == *owner)
        .ok_or(StructureRunEventError::Ownership)?;
    let signal = RunSignal {
        case_id: active_case.0.clone(),
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        attempt_number: run.attempt_number,
        sequence: run.event_sequence,
        scope: RunSignalScope::Run,
    };
    signal
        .validate()
        .map_err(|_| StructureRunEventError::InvalidScope)?;
    Ok(signal)
}
