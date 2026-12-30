use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, RunOwner};
use persistence_sqlite::repositories::ActivityRecord;
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::RunActivityRegistration;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::RunRepoError;
use persistence_sqlite::repositories::StructureActivityRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::repositories::MAX_DEPENDENCIES;
use persistence_sqlite::repositories::MAX_RECORD_BYTES;
use persistence_sqlite::repositories::MAX_REGISTRATION_BATCH;
use persistence_sqlite::repositories::MAX_REGISTRATION_BYTES;
use persistence_sqlite::repositories::MAX_REGISTRATION_DEPENDENCIES;

use super::{ActivityDag, ActivityDefinition, ExecutionContext, RuntimeError, RuntimeStart};

pub(super) fn visit_persisted_activities(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    owner: &RunOwner,
    policy: &domain::structure::StructureResourcePolicy,
    mut visit: impl FnMut(Vec<RunActivity>) -> Result<(), RuntimeError>,
) -> Result<(), RuntimeError> {
    let repository = StructureRunRepo::new(connection);
    let mut request = RunPageRequest {
        limit: policy.page_rows.min(policy.active_work_items).min(512) as u16,
        max_bytes: policy.page_bytes.min(4 * 1024 * 1024) as u32,
        cursor: None,
    };
    loop {
        let page = repository.list_activities(&owner.key, &owner.attempt_id, request.clone())?;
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
    let running = StructureRunRepo::new(&*start.connection).owner_is_running(owner)?;
    if !running {
        return Err(RuntimeError::LostOwner);
    }
    Ok(())
}

pub(super) fn require_running_activity<'a>(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    context: &ExecutionContext<'a>,
    activity: &ActivityDefinition,
) -> Result<&'a RunOwner, RuntimeError> {
    let path = connection.database_path().ok_or(RuntimeError::LostOwner)?;
    if std::fs::canonicalize(path)? != context.case_root.join("app.db").canonicalize()? {
        return Err(RuntimeError::LostOwner);
    }
    let owner = context.owner;
    if owner.key.case_id != context.request.case_id {
        return Err(RuntimeError::LostOwner);
    }
    if activity.stage == domain::structure::StructureStage::AtomicPublication
        && context.request.adapter_hints.contains("native-collection")
    {
        context.check_active()?;
        let revisions = persistence_sqlite::repositories::SourceRevisionRepo::new(connection);
        for capture in &context.request.source_scope {
            revisions
                .require_current(&capture.source)
                .map_err(super::native_catalog::catalog_database_error)?;
        }
    }
    let running = StructureRunRepo::new(connection).activity_is_running(
        owner,
        &activity.key()?,
        &activity.definition_digest()?,
    )?;
    if !running {
        return Err(RuntimeError::LostOwner);
    }
    context
        .consumers
        .require_active(connection, owner, activity)?;
    Ok(owner)
}

pub(super) fn register(
    start: &mut RuntimeStart<'_>,
    activity_run_id: &str,
    dag: &ActivityDag,
    keys: &BTreeSet<String>,
    binding: Option<&(
        String,
        String,
        String,
        persistence_sqlite::repositories::RunBindingProgress,
    )>,
) -> Result<BTreeMap<String, ActivityState>, RuntimeError> {
    if keys.is_empty() {
        if let Some((adapter, operation, anchor, progress)) = binding {
            let owner = start.owner;
            start
                .connection
                .with_immediate_tx(|transaction| -> Result<(), RuntimeError> {
                    StructureRunRepo::new(transaction).save_binding_progress_in_transaction(
                        owner, adapter, operation, anchor, *progress,
                    )?;
                    Ok(())
                })?;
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
                    definition_blake3: definition.definition_digest()?,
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
    let owner = start.owner;
    start
        .connection
        .with_immediate_tx(|transaction| -> Result<(), RuntimeError> {
            register_batches(transaction, owner, &definitions)?;
            persistence_sqlite::repositories::StructureRunControlRepo::new(transaction)
                .record_work_members_in_transaction(owner, keys)
                .map_err(super::target_control::TargetControlError::from)?;
            if let Some((adapter, operation, anchor, progress)) = binding {
                StructureRunRepo::new(transaction).save_binding_progress_in_transaction(
                    owner, adapter, operation, anchor, *progress,
                )?;
            }
            Ok(())
        })?;
    let repository = StructureActivityRepo::new(&*start.connection);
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
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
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
    let repository = StructureRunRepo::new(transaction);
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
