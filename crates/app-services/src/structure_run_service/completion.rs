use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    ByteRange, RunOwner, RunState, StructureGoal, StructureRequest, TargetSelector, TargetStatus,
};
use evidence_access::structure_access::{acquire_registered_scope, TargetAccessError};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo, structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::StructureRunRepo,
};
use source_kernel::source_runtime::{lease::SourcePublicationFence, read_scope::SourceReadScope};

use super::StructureRunServiceError;
use source_reconstruction::structure_runtime::{registered_source_seed, source_scope_id};

pub(super) fn capture_scopes(
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    request: &StructureRequest,
) -> Result<BTreeMap<String, SourceReadScope>, StructureRunServiceError> {
    let scope_id = source_scope_id(request)?;
    let mut scopes = BTreeMap::new();
    for capture in &request.source_scope {
        let seed = registered_source_seed(connection, capture, &scope_id)?;
        let mut targets = request
            .targets
            .iter()
            .filter(|target| target.view_id() == seed.capability.view_id)
            .cloned()
            .collect::<Vec<_>>();
        if targets.is_empty() && request.goals.contains(&StructureGoal::Inventory) {
            let domain::structure::TargetCoverage::Bytes(coverage) = seed.capability.coverage
            else {
                return Err(StructureRunServiceError::InvalidRequest);
            };
            targets.push(TargetSelector::Block {
                view_id: seed.capability.view_id,
                range: ByteRange::new(0, coverage.target_size.min(4096))
                    .map_err(|_| StructureRunServiceError::InvalidRequest)?,
            });
        }
        let current = SourceRevisionRepo::new(connection)
            .current(&capture.source.case_id, &capture.source.source_id)?
            .0;
        if current != capture.source {
            continue;
        }
        let scope = match acquire_registered_scope(connection, root, &capture.source) {
            Ok(scope) => scope,
            Err(TargetAccessError::Database(
                persistence_sqlite::DbError::SourceRevisionChanged,
            )) => continue,
            Err(TargetAccessError::Io(error))
                if source_reconstruction::structure_runtime::classify_input_error(&error)
                    .is_some() =>
            {
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        for target in targets {
            scopes.insert(
                target
                    .identity()
                    .map_err(|_| StructureRunServiceError::InvalidRequest)?,
                scope.clone(),
            );
        }
    }
    Ok(scopes)
}

pub(super) fn finish_outcome(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    outcome: Result<RunState, StructureRunServiceError>,
) -> Result<RunState, StructureRunServiceError> {
    match outcome {
        Ok(state) => Ok(state),
        Err(finalization) => {
            let recovery = StructureRunRepo::new(connection).transition(
                owner,
                RunState::Running,
                RunState::Interrupted,
            );
            match recovery {
                Ok(_) => Err(finalization),
                Err(recovery) => Err(StructureRunServiceError::FinalizationRecovery {
                    finalization: Box::new(finalization),
                    recovery,
                }),
            }
        }
    }
}

pub(super) fn commit_report(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    scopes: &BTreeMap<String, SourceReadScope>,
    report: &source_reconstruction::structure_runtime::RuntimeReport,
    cancelled: bool,
) -> Result<RunState, StructureRunServiceError> {
    let scopes = proven_scopes(scopes, report)?;
    let _fence = if scopes.is_empty() {
        None
    } else {
        Some(SourcePublicationFence::for_read_scopes(
            connection, &scopes,
        )?)
    };
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let revisions = SourceRevisionRepo::new(&transaction);
    for scope in &scopes {
        scope.validate()?;
        revisions.require_current(scope.source())?;
    }
    let repository = StructureRunRepo::new(&transaction);
    for result in &report.target_results {
        repository.record_target_in_transaction(owner, result)?;
    }
    let inputs = StructureRunInputRepo::new(&transaction).current_attempt_statistics(owner)?;
    let state = classify(report, cancelled, inputs.failed);
    repository.transition_in_transaction(owner, RunState::Running, state)?;
    for scope in &scopes {
        scope.validate()?;
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(state)
}

fn proven_scopes(
    scopes: &BTreeMap<String, SourceReadScope>,
    report: &source_reconstruction::structure_runtime::RuntimeReport,
) -> Result<Vec<SourceReadScope>, StructureRunServiceError> {
    let mut required = BTreeSet::new();
    let mut selected = Vec::new();
    for result in &report.target_results {
        if !matches!(
            result.status,
            TargetStatus::Verified | TargetStatus::Partial
        ) {
            continue;
        }
        let scope = scopes
            .get(&result.target_id)
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        if required.insert(scope.fingerprint().to_owned()) {
            selected.push(scope.clone());
        }
    }
    Ok(selected)
}

fn classify(
    report: &source_reconstruction::structure_runtime::RuntimeReport,
    cancelled: bool,
    failed_inputs: u64,
) -> RunState {
    if cancelled {
        return RunState::Cancelled;
    }
    let verified = report
        .target_results
        .iter()
        .filter(|result| result.status == TargetStatus::Verified)
        .count();
    let partial = report
        .target_results
        .iter()
        .any(|result| result.status == TargetStatus::Partial);
    if verified > 0
        && verified == report.target_results.len()
        && report.pending_bindings == 0
        && failed_inputs == 0
    {
        RunState::Succeeded
    } else if verified > 0 || partial {
        RunState::Partial
    } else {
        RunState::Failed
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_run_completion.rs"]
mod tests;
