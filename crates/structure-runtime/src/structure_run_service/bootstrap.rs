use std::collections::BTreeSet;

use domain::structure::{
    ActivityState, BootstrapActivityDefinition, SourceCaptureRef, StructureBootstrapResult,
    StructureInputRef, StructureSubmission,
};
use persistence_sqlite::repositories::{
    structure_intake_repo::{StructureIntakeRepo, StructureIntakeState},
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{RunActivityUpdate, StructureRunRepo, MAX_REGISTRATION_BATCH},
};

use super::{
    StructureRunExecution, StructureRunServiceError, STRUCTURE_ENGINE_VERSION, STRUCTURE_RUN_POLICY,
};
use crate::structure_intake_service::{load_structure_intake_definition, StructureIntakeExecution};

pub(super) fn execute_inputs(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
) -> Result<Vec<SourceCaptureRef>, StructureRunServiceError> {
    let required =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            execution.connection,
        )
        .required_input_source_ids(execution.owner)
        .map_err(crate::structure_runtime::target_control::TargetControlError::from)
        .map_err(crate::structure_runtime::RuntimeError::from)?;
    let mut definitions = Vec::new();
    let mut captures = Vec::new();
    for input in &submission.inputs {
        match input {
            StructureInputRef::Registered { capture } => captures.push(capture.clone()),
            StructureInputRef::Intake { intake } => {
                if !required.contains(&intake.source_id) {
                    let historical = StructureIntakeRepo::new(execution.connection)
                        .find(&submission.case_id, &intake.ticket_id)?
                        .ok_or(StructureRunServiceError::InvalidRequest)?;
                    if let Some(capture) = historical.capture {
                        captures.push(capture);
                    }
                    continue;
                }
                let definition = load_structure_intake_definition(
                    execution.connection,
                    execution.active_case_id,
                    &intake.ticket_id,
                )?;
                definitions.push(BootstrapActivityDefinition::new(
                    definition,
                    STRUCTURE_ENGINE_VERSION,
                    STRUCTURE_RUN_POLICY,
                    BTreeSet::new(),
                )?);
            }
        }
    }
    let repository = StructureRunRepo::new(execution.connection);
    for batch in definitions.chunks(MAX_REGISTRATION_BATCH) {
        repository.register_bootstrap_activities(execution.owner, batch)?;
    }
    for definition in &definitions {
        begin_input(execution, definition)?;
        let intake = StructureIntakeRepo::new(execution.connection)
            .find(&submission.case_id, &definition.bootstrap.input.ticket_id)?
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        let intake_owner = if intake.state == StructureIntakeState::Pending {
            execution.owner.owner_id.as_str()
        } else {
            intake
                .owner_id
                .as_deref()
                .ok_or(StructureRunServiceError::InvalidRequest)?
        };
        let intake_execution = StructureIntakeExecution {
            connection: execution.connection,
            case_root: execution.case_root,
            active_case_id: execution.active_case_id,
            definition: &definition.bootstrap,
            owner_id: intake_owner,
            cancel: execution.cancel,
            content_workers: super::worker_limits::import_workers(submission)
                .min(submission.resource_policy.readers as usize),
        };
        if intake.state == StructureIntakeState::Pending {
            let recovered = StructureIntakeRepo::new(execution.connection)
                .recover_pending_for_run(execution.owner, definition)?;
            if recovered {
                let input = &definition.bootstrap.input;
                source_kernel::source_runtime::invalidate_source(&input.case_id, &input.source_id);
            }
        }
        let result = super::bootstrap_observation::execute(
            execution,
            definition,
            submission,
            intake_execution,
        )?;
        persist_result(execution, definition, &result)?;
        if let Some(capture) = result.capture() {
            captures.push(capture.clone());
        }
    }
    Ok(captures)
}

fn begin_input(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
) -> Result<(), StructureRunServiceError> {
    let repository = StructureRunRepo::new(execution.connection);
    let key = definition.key()?;
    for (expected, next) in [
        (ActivityState::Pending, ActivityState::Ready),
        (ActivityState::Ready, ActivityState::Admitted),
        (ActivityState::Admitted, ActivityState::Running),
    ] {
        repository.transition_activity(
            execution.owner,
            RunActivityUpdate {
                work_key: &key,
                expected,
                next,
                receipt: None,
                failure: None,
            },
        )?;
    }
    Ok(())
}

fn persist_result(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    result: &StructureBootstrapResult,
) -> Result<(), StructureRunServiceError> {
    let key = definition.key()?;
    let (state, receipt, failure) = match result {
        StructureBootstrapResult::Frozen { receipt } => {
            (ActivityState::Succeeded, Some(receipt.id.as_str()), None)
        }
        StructureBootstrapResult::Observed { receipt } => {
            (ActivityState::Succeeded, Some(receipt.id.as_str()), None)
        }
        StructureBootstrapResult::Failed { failure, .. } => (
            if matches!(failure, domain::structure::TargetFailure::Cancelled { .. }) {
                ActivityState::Cancelled
            } else {
                ActivityState::Failed
            },
            None,
            Some(failure),
        ),
    };
    let transaction = rusqlite::Transaction::new_unchecked(
        execution.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    StructureRunRepo::new(&transaction).transition_activity_in_transaction(
        execution.owner,
        RunActivityUpdate {
            work_key: &key,
            expected: ActivityState::Running,
            next: state,
            receipt,
            failure,
        },
    )?;
    StructureRunInputRepo::new(&transaction).insert_in_transaction(
        execution.owner,
        definition,
        result,
    )?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
