use std::collections::{BTreeMap, BTreeSet};

use domain::structure::ActivityState;
use persistence_sqlite::repositories::structure_activity_repo::StructureActivityRepo;

use super::{ActivityDag, RuntimeError, RuntimeStart};

pub(super) fn register(
    start: &RuntimeStart<'_>,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
) -> Result<BTreeMap<String, ActivityState>, RuntimeError> {
    let owner = super::persistence::owner(start)?;
    super::persistence::register(start, &owner, dag, keys)?;
    read_states(start, keys)
}

fn read_states(
    start: &RuntimeStart<'_>,
    keys: &BTreeSet<String>,
) -> Result<BTreeMap<String, ActivityState>, RuntimeError> {
    let repository = StructureActivityRepo::new(start.connection);
    keys.iter()
        .map(|key| {
            let stored = repository
                .get(&start.request.case_id, start.run_id, key)?
                .ok_or(RuntimeError::LostOwner)?;
            if stored.attempt_id != start.attempt_id || stored.owner_id != start.owner_id {
                return Err(RuntimeError::LostOwner);
            }
            Ok((key.clone(), stored.state))
        })
        .collect()
}
