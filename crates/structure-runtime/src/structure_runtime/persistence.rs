use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, RunOwner, RunState};
use persistence_sqlite::repositories::{
    structure_activity_repo::ActivityRecord,
    structure_run_repo::{
        RunActivityRegistration, RunRepoError, StructureRunRepo, MAX_DEPENDENCIES,
        MAX_RECORD_BYTES, MAX_REGISTRATION_BATCH, MAX_REGISTRATION_BYTES,
        MAX_REGISTRATION_DEPENDENCIES,
    },
};

use super::{ActivityDag, ActivityDefinition, ExecutionContext, RuntimeError, RuntimeStart};

pub(super) fn owner(start: &RuntimeStart<'_>) -> Result<RunOwner, RuntimeError> {
    current_owner(
        start.connection,
        &start.request.case_id,
        start.run_id,
        start.attempt_id,
        start.owner_id,
    )
}

fn current_owner(
    connection: &rusqlite::Connection,
    case_id: &str,
    activity_run_id: &str,
    attempt_id: &str,
    owner_id: &str,
) -> Result<RunOwner, RuntimeError> {
    let repository = StructureRunRepo::new(connection);
    let owner = repository
        .find_owner_by_activity_run_id(case_id, activity_run_id)?
        .ok_or(RuntimeError::LostOwner)?;
    if owner.attempt_id != attempt_id
        || owner.owner_id != owner_id
        || owner
            .activity_run_id()
            .map_err(|_| RuntimeError::LostOwner)?
            != activity_run_id
    {
        return Err(RuntimeError::LostOwner);
    }
    let current = repository.get(&owner.key)?.ok_or(RuntimeError::LostOwner)?;
    let attempt = repository
        .get_attempt(&owner.key, &owner.attempt_id)?
        .ok_or(RuntimeError::LostOwner)?;
    if current.registration.owner != owner
        || current.state != RunState::Running
        || attempt.owner != owner
        || attempt.state != RunState::Running
    {
        return Err(RuntimeError::LostOwner);
    }
    Ok(owner)
}

pub(super) fn require_running_activity(
    connection: &rusqlite::Connection,
    context: &ExecutionContext<'_>,
    activity: &ActivityDefinition,
) -> Result<RunOwner, RuntimeError> {
    let path = connection.path().ok_or(RuntimeError::LostOwner)?;
    if std::fs::canonicalize(path)? != context.case_root.join("app.db").canonicalize()? {
        return Err(RuntimeError::LostOwner);
    }
    let mut statement = connection
        .prepare(
            "SELECT link.activity_run_id FROM structure_run_activity_links AS link
         JOIN structure_runs AS run ON run.case_id=link.case_id AND run.run_id=link.run_id
             AND run.current_attempt_id=link.attempt_id
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
             AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         WHERE link.case_id=?1 AND link.attempt_id=?2 AND run.owner_id=?3
             AND link.work_key=?4 AND run.state='running' AND activity.state='running'
             AND activity.definition_sha256=?5 LIMIT 2",
        )
        .map_err(persistence_sqlite::DbError::from)?;
    let namespaces = statement
        .query_map(
            rusqlite::params![
                context.request.case_id,
                context.attempt_id,
                context.owner_id,
                activity.key()?,
                activity.definition_digest()?,
            ],
            |row| row.get::<_, String>(0),
        )
        .map_err(persistence_sqlite::DbError::from)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(persistence_sqlite::DbError::from)?;
    let [stored] = namespaces.as_slice() else {
        return Err(RuntimeError::LostOwner);
    };
    let owner = current_owner(
        connection,
        &context.request.case_id,
        stored,
        context.attempt_id,
        context.owner_id,
    )?;
    let record =
        persistence_sqlite::repositories::structure_activity_repo::StructureActivityRepo::new(
            connection,
        )
        .get(&context.request.case_id, stored, &activity.key()?)?
        .ok_or(RuntimeError::LostOwner)?;
    if record.state != ActivityState::Running
        || record.attempt_id != context.attempt_id
        || record.owner_id != context.owner_id
        || record.definition_sha256 != activity.definition_digest()?
    {
        return Err(RuntimeError::LostOwner);
    }
    context
        .consumers
        .require_active(connection, &owner, activity)?;
    Ok(owner)
}

pub(super) fn register(
    start: &RuntimeStart<'_>,
    owner: &RunOwner,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
) -> Result<(), RuntimeError> {
    if keys.is_empty() {
        return Ok(());
    }
    let ordered = registration_order(dag, keys)?;
    let definitions = ordered
        .iter()
        .map(|key| {
            let definition = dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
            Ok(RunActivityRegistration {
                activity: ActivityRecord {
                    case_id: start.request.case_id.clone(),
                    run_id: start.run_id.into(),
                    work_key: key.clone(),
                    attempt_id: start.attempt_id.into(),
                    owner_id: start.owner_id.into(),
                    definition_sha256: definition.definition_digest()?,
                    input_capability_ids: definition.work.input_capability_versions.clone(),
                    target_id: definition
                        .subject
                        .identity()
                        .map_err(|_| RuntimeError::InvalidDefinition)?,
                    state: ActivityState::Pending,
                    output_receipt: None,
                    failure: None,
                },
                definition: serde_json::to_value(definition)
                    .map_err(|_| RuntimeError::InvalidDefinition)?,
                dependencies: definition.dependencies.clone(),
            })
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    register_batches(start, owner, &definitions)?;
    Ok(())
}

pub(super) fn registration_order(
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
) -> Result<Vec<String>, RuntimeError> {
    let mut incoming = BTreeMap::<String, usize>::new();
    let mut dependants = BTreeMap::<String, Vec<String>>::new();
    for key in keys {
        let definition = dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
        let mut count = 0;
        for dependency in &definition.dependencies {
            if dag.get(dependency).is_none() {
                return Err(RuntimeError::MissingDependency);
            }
            if let Some(dependency) = keys.get(dependency) {
                count += 1;
                dependants
                    .entry(dependency.clone())
                    .or_default()
                    .push(key.clone());
            }
        }
        incoming.insert(key.clone(), count);
    }
    let mut ready = incoming
        .iter()
        .filter(|(_, count)| **count == 0)
        .map(|(key, _)| key.clone())
        .collect::<BTreeSet<_>>();
    let mut ordered = Vec::with_capacity(keys.len());
    while let Some(key) = ready.pop_first() {
        if let Some(children) = dependants.get(&key) {
            for child in children {
                let count = incoming
                    .get_mut(child)
                    .ok_or(RuntimeError::InvalidDefinition)?;
                *count -= 1;
                if *count == 0 {
                    ready.insert(child.clone());
                }
            }
        }
        ordered.push(key);
    }
    if ordered.len() != keys.len() {
        return Err(RuntimeError::DependencyCycle);
    }
    Ok(ordered)
}

fn register_batches(
    start: &RuntimeStart<'_>,
    owner: &RunOwner,
    definitions: &[RunActivityRegistration],
) -> Result<(), RuntimeError> {
    let sizes = definitions
        .iter()
        .map(|registration| {
            let bytes = serde_json::to_vec(&registration.definition)
                .map_err(|_| RuntimeError::InvalidDefinition)?
                .len();
            if bytes > MAX_RECORD_BYTES {
                return Err(RunRepoError::Limit("record bytes").into());
            }
            if registration.dependencies.len() > MAX_DEPENDENCIES {
                return Err(RunRepoError::Limit("activity dependencies").into());
            }
            Ok(bytes)
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    let repository = StructureRunRepo::new(start.connection);
    let (mut first, mut bytes, mut dependencies) = (0, 0, 0);
    for (index, registration) in definitions.iter().enumerate() {
        let count = registration.dependencies.len();
        if index - first == MAX_REGISTRATION_BATCH
            || bytes + sizes[index] > MAX_REGISTRATION_BYTES
            || dependencies + count > MAX_REGISTRATION_DEPENDENCIES
        {
            repository.register_activities(owner, &definitions[first..index])?;
            first = index;
            bytes = 0;
            dependencies = 0;
        }
        bytes += sizes[index];
        dependencies += count;
    }
    if first < definitions.len() {
        repository.register_activities(owner, &definitions[first..])?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_persistence.rs"]
mod tests;
