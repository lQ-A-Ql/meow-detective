use std::collections::BTreeSet;

use domain::structure::{
    ActivityState, BootstrapActivityDefinition, SourceCaptureRef, StructureBootstrapResult,
    StructureInputRef,
};
use persistence_sqlite::repositories::{
    structure_intake_repo::{StructureIntakeRepo, StructureIntakeState},
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{RunActivityUpdate, StructureRunRepo, MAX_REGISTRATION_BATCH},
};

use super::{
    StructureRunExecution, StructureRunServiceError, ValidatedRun, STRUCTURE_ENGINE_VERSION,
    STRUCTURE_RUN_POLICY,
};
use crate::structure_intake_service::{load_structure_intake_definition, StructureIntakeExecution};

pub(super) fn execute_inputs(
    execution: &StructureRunExecution<'_>,
    run: &ValidatedRun,
    selection: &crate::structure_runtime::target_control::PreparedAttemptSelection,
) -> Result<Vec<SourceCaptureRef>, StructureRunServiceError> {
    let submission = &run.submission;
    let consumers = &selection.input_consumers;
    let required = &selection.selection.input_source_ids;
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
        let targets = consumers
            .get(&definition.bootstrap.input.source_id)
            .ok_or(StructureRunServiceError::InvalidRequest)?;
        let result = execute_input(execution, definition, run, targets)?;
        persist_result(execution, definition, &result)?;
        if let Some(capture) = result.capture() {
            captures.push(capture.clone());
        }
    }
    Ok(captures)
}

fn execute_input(
    execution: &StructureRunExecution<'_>,
    definition: &BootstrapActivityDefinition,
    run: &ValidatedRun,
    consumers: &BTreeSet<String>,
) -> Result<StructureBootstrapResult, StructureRunServiceError> {
    let controls = StructureRunControlRepo::new(execution.connection);
    let child = if let Some(scope) = &run.cancellation {
        match controls.cancellation(execution.owner)? {
            Some(RunControlScope::Run) => {
                scope.cancel()?;
            }
            Some(RunControlScope::Targets { target_ids }) => {
                scope.synchronize_cancelled(&target_ids)?;
            }
            None => {}
        }
        Some(scope.register_child(&definition.key()?, consumers)?)
    } else {
        None
    };
    let cancel = child
        .as_ref()
        .map(|child| child.cancel_token())
        .unwrap_or_else(|| execution.cancel.clone());
    let input_execution = StructureRunExecution {
        cancel: &cancel,
        ..*execution
    };
    let validate = |connection: &rusqlite::Connection| {
        super::bootstrap_control::require_active(connection, execution.owner, consumers)
    };
    let intake = StructureIntakeRepo::new(execution.connection)
        .find(
            &run.submission.case_id,
            &definition.bootstrap.input.ticket_id,
        )?
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    let intake_owner = if intake.state == StructureIntakeState::Pending {
        execution.owner.owner_id.as_str()
    } else {
        intake
            .owner_id
            .as_deref()
            .ok_or(StructureRunServiceError::InvalidRequest)?
    };
    if intake.state == StructureIntakeState::Pending
        && StructureIntakeRepo::new(execution.connection)
            .recover_pending_for_run(execution.owner, definition)?
    {
        let input = &definition.bootstrap.input;
        source_kernel::source_runtime::invalidate_source(&input.case_id, &input.source_id);
    }
    let intake_execution = StructureIntakeExecution {
        connection: execution.connection,
        case_root: execution.case_root,
        active_case_id: execution.active_case_id,
        definition: &definition.bootstrap,
        owner_id: intake_owner,
        cancel: &cancel,
        deadline_unix_ms: run.submission.resource_policy.deadline_unix_ms,
        validate_publication: Some(&validate),
    };
    let preparation = if intake.state == StructureIntakeState::Pending {
        match super::bootstrap_control::admit(definition.bootstrap.source_kind, &cancel) {
            Ok(workspace) => Some(workspace),
            Err(error) => {
                return super::bootstrap_control::fail_admission(intake_execution, error);
            }
        }
    } else {
        None
    };
    let _resources = preparation
        .as_ref()
        .map(|workspace| workspace.pool().enter());
    super::bootstrap_observation::execute(&input_execution, definition, run, intake_execution)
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
