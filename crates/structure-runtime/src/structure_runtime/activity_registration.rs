use std::collections::{BTreeMap, BTreeSet};

use domain::structure::ActivityState;
use persistence_sqlite::repositories::structure_activity_repo::StructureActivityRepo;

use super::{ActivityDag, RuntimeError, RuntimeStart};

pub(super) fn register(
    start: &RuntimeStart<'_>,
    activity_run_id: &str,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
) -> Result<BTreeMap<String, ActivityState>, RuntimeError> {
    super::persistence::register(start, activity_run_id, dag, keys)?;
    read_states(start, activity_run_id, keys)
}

fn read_states(
    start: &RuntimeStart<'_>,
    activity_run_id: &str,
    keys: &BTreeSet<String>,
) -> Result<BTreeMap<String, ActivityState>, RuntimeError> {
    let repository = StructureActivityRepo::new(start.connection);
    keys.iter()
        .map(|key| {
            let stored = repository
                .get(&start.request.case_id, activity_run_id, key)?
                .ok_or(RuntimeError::LostOwner)?;
            if stored.attempt_id != start.owner.attempt_id
                || stored.owner_id != start.owner.owner_id
            {
                return Err(RuntimeError::LostOwner);
            }
            Ok((key.clone(), stored.state))
        })
        .collect()
}
