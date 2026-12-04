use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, RunOwner};
use persistence_sqlite::repositories::{
    structure_activity_repo::{ActivityRecord, StructureActivityRepo},
    structure_run_repo::{
        RunActivity, RunActivityRegistration, RunPageRequest, RunRepoError, StructureRunRepo,
        MAX_DEPENDENCIES, MAX_RECORD_BYTES, MAX_REGISTRATION_BATCH, MAX_REGISTRATION_BYTES,
        MAX_REGISTRATION_DEPENDENCIES,
    },
};

use super::{ActivityDag, ActivityDefinition, ExecutionContext, RuntimeError, RuntimeStart};

pub(super) fn visit_persisted_activities(
    start: &RuntimeStart<'_>,
    mut visit: impl FnMut(Vec<RunActivity>) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    let repository = StructureRunRepo::new(start.connection);
    let policy = &start.request.resource_policy;
    let mut request = RunPageRequest {
        limit: policy.page_rows.min(policy.active_work_items).min(512) as u16,
        max_bytes: policy.page_bytes.min(4 * 1024 * 1024) as u32,
        cursor: None,
    };
    loop {
        let page = repository.list_activities(
            &start.owner.key,
            &start.owner.attempt_id,
            request.clone(),
        )?;
        visit(page.entries)?;
        request.cursor = page.next_cursor;
        if request.cursor.is_none() {
            return Ok(());
        }
    }
}

pub(super) fn require_running_owner(start: &RuntimeStart<'_>) -> Result<(), RuntimeError> {
    let owner = start.owner;
    if owner.key.case_id != start.request.case_id {
        return Err(RuntimeError::LostOwner);
    }
    let running: bool = start
        .connection
        .query_row(
            "SELECT EXISTS (
                SELECT 1 FROM structure_runs AS run
                JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                    AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
                WHERE run.case_id=?1 AND run.run_id=?2 AND run.current_attempt_id=?3
                    AND run.owner_id=?4 AND run.state='running'
                    AND attempt.owner_id=?4 AND attempt.state='running'
             )",
            rusqlite::params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
            ],
            |row| row.get(0),
        )
        .map_err(persistence_sqlite::DbError::from)?;
    if !running {
        return Err(RuntimeError::LostOwner);
    }
    Ok(())
}

pub(super) fn require_running_activity<'a>(
    connection: &rusqlite::Connection,
    context: &ExecutionContext<'a>,
    activity: &ActivityDefinition,
) -> Result<&'a RunOwner, RuntimeError> {
    let path = connection.path().ok_or(RuntimeError::LostOwner)?;
    if std::fs::canonicalize(path)? != context.case_root.join("app.db").canonicalize()? {
        return Err(RuntimeError::LostOwner);
    }
    let owner = context.owner;
    if owner.key.case_id != context.request.case_id {
        return Err(RuntimeError::LostOwner);
    }
    let running: bool = connection
        .query_row(
            "SELECT EXISTS (
         SELECT 1 FROM structure_run_activity_links AS link
         JOIN structure_runs AS run ON run.case_id=link.case_id AND run.run_id=link.run_id
             AND run.current_attempt_id=link.attempt_id
         JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
             AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
             AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3 AND run.owner_id=?4
             AND link.work_key=?5 AND run.state='running' AND attempt.state='running'
             AND attempt.owner_id=?4 AND activity.state='running'
             AND activity.attempt_id=?3 AND activity.owner_id=?4
             AND activity.definition_sha256=?6)",
            rusqlite::params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                activity.key()?,
                activity.definition_digest()?,
            ],
            |row| row.get(0),
        )
        .map_err(persistence_sqlite::DbError::from)?;
    if !running {
        return Err(RuntimeError::LostOwner);
    }
    context
        .consumers
        .require_active(connection, owner, activity)?;
    Ok(owner)
}

pub(super) fn register(
    start: &RuntimeStart<'_>,
    activity_run_id: &str,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
    binding: Option<&(
        String,
        String,
        String,
        persistence_sqlite::repositories::structure_run_repo::RunBindingProgress,
    )>,
) -> Result<BTreeMap<String, ActivityState>, RuntimeError> {
    if keys.is_empty() {
        if let Some((adapter, operation, anchor, progress)) = binding {
            let transaction = rusqlite::Transaction::new_unchecked(
                start.connection,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(persistence_sqlite::DbError::from)?;
            StructureRunRepo::new(&transaction).save_binding_progress_in_transaction(
                start.owner,
                adapter,
                operation,
                anchor,
                *progress,
            )?;
            transaction
                .commit()
                .map_err(persistence_sqlite::DbError::from)?;
        }
        return Ok(BTreeMap::new());
    }
    let ordered = registration_order(dag, keys)?;
    let definitions = ordered
        .iter()
        .map(|key| {
            let definition = dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
            Ok(RunActivityRegistration {
                activity: ActivityRecord {
                    case_id: start.request.case_id.clone(),
                    run_id: activity_run_id.into(),
                    work_key: key.clone(),
                    attempt_id: start.owner.attempt_id.clone(),
                    owner_id: start.owner.owner_id.clone(),
                    definition_sha256: definition.definition_digest()?,
                    input_capability_ids: definition.work.input_capability_versions.clone(),
                    target_id: definition
                        .subject
                        .identity()
                        .map_err(|_| RuntimeError::InvalidDefinition)?,
                    state: domain::structure::ActivityState::Pending,
                    output_receipt: None,
                    failure: None,
                },
                definition: serde_json::to_value(definition)
                    .map_err(|_| RuntimeError::InvalidDefinition)?,
                dependencies: definition.dependencies.clone(),
            })
        })
        .collect::<Result<Vec<_>, RuntimeError>>()?;
    let transaction = rusqlite::Transaction::new_unchecked(
        start.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    register_batches(start, start.owner, &definitions)?;
    persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
        &transaction,
    )
    .record_work_members_in_transaction(start.owner, keys)
    .map_err(super::target_control::TargetControlError::from)?;
    if let Some((adapter, operation, anchor, progress)) = binding {
        StructureRunRepo::new(&transaction).save_binding_progress_in_transaction(
            start.owner,
            adapter,
            operation,
            anchor,
            *progress,
        )?;
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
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
            if !dag.has_dependency(dependency) {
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
            repository.register_activities_in_transaction(owner, &definitions[first..index])?;
            first = index;
            bytes = 0;
            dependencies = 0;
        }
        bytes += sizes[index];
        dependencies += count;
    }
    if first < definitions.len() {
        repository.register_activities_in_transaction(owner, &definitions[first..])?;
    }
    Ok(())
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_persistence.rs"]
mod tests;
