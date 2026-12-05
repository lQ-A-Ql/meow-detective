use domain::{
    structure::{
        CapabilityKind, ConflictReason, StructureBootstrapDefinition, StructureBootstrapResult,
        TargetFailure,
    },
    CaseId, DataSourceId,
};
use persistence_sqlite::repositories::structure_intake_repo::{
    StructureIntakeRecord, StructureIntakeRepo, StructureIntakeState,
};

use super::{
    capture, completion, locator::IntakeLocator, persistence, registration,
    CapturedStructureIntake, StructureIntakeExecution, StructureIntakeScan,
    StructureIntakeServiceError,
};

pub fn execute_structure_intake(
    execution: StructureIntakeExecution<'_>,
) -> Result<StructureBootstrapResult, StructureIntakeServiceError> {
    match scan_structure_intake(execution)? {
        StructureIntakeScan::Complete(result) => Ok(*result),
        StructureIntakeScan::Captured(captured) => freeze_structure_intake(execution, *captured),
    }
}

pub fn scan_structure_intake(
    execution: StructureIntakeExecution<'_>,
) -> Result<StructureIntakeScan, StructureIntakeServiceError> {
    validate_execution(&execution)?;
    registration::validate_case_directory(&execution)?;
    let (record, locator) = authorized_record(&execution)?;
    if record.state != StructureIntakeState::Pending {
        if record.owner_id.as_deref() != Some(execution.owner_id) {
            return Err(StructureIntakeServiceError::LostOwner);
        }
        return Ok(StructureIntakeScan::Complete(Box::new(terminal_result(
            &execution, &record, &locator,
        )?)));
    }
    if execution.definition.source_kind.requires_observation() {
        return Err(StructureIntakeServiceError::ObservationRequired);
    }
    let input = &execution.definition.input;
    let repo = StructureIntakeRepo::new(execution.connection);
    if !repo.claim(&input.case_id, &input.ticket_id, execution.owner_id)? {
        return Err(StructureIntakeServiceError::LostOwner);
    }
    let captured = match scan(&execution, &locator) {
        Ok((control, captured)) => CapturedStructureIntake {
            definition: execution.definition.clone(),
            owner_id: execution.owner_id.into(),
            case_root: execution
                .case_root
                .canonicalize()
                .map_err(capture::input_io)?,
            locator,
            control,
            captured,
        },
        Err(error) => {
            return Ok(StructureIntakeScan::Complete(Box::new(
                record_input_failure(&execution, error)?,
            )))
        }
    };
    Ok(StructureIntakeScan::Captured(Box::new(captured)))
}

pub fn freeze_structure_intake(
    execution: StructureIntakeExecution<'_>,
    captured: CapturedStructureIntake,
) -> Result<StructureBootstrapResult, StructureIntakeServiceError> {
    validate_execution(&execution)?;
    registration::validate_case_directory(&execution)?;
    if captured.definition != *execution.definition
        || captured.owner_id != execution.owner_id
        || captured.case_root
            != execution
                .case_root
                .canonicalize()
                .map_err(capture::input_io)?
    {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    require_owner(&execution)?;
    match completion::complete(
        &execution,
        &captured.locator,
        &captured.control,
        captured.captured,
    ) {
        Ok(receipt) => Ok(StructureBootstrapResult::Observed {
            receipt: Box::new(receipt),
        }),
        Err(error) => record_input_failure(&execution, error),
    }
}

pub fn load_structure_intake_result(
    connection: &rusqlite::Connection,
    case_root: &std::path::Path,
    active_case_id: &CaseId,
    definition: &StructureBootstrapDefinition,
) -> Result<Option<StructureBootstrapResult>, StructureIntakeServiceError> {
    definition.validate()?;
    if definition.input.case_id != active_case_id.0 {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    let stored = StructureIntakeRepo::new(connection)
        .find(&definition.input.case_id, &definition.input.ticket_id)?
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    let locator = IntakeLocator::from_record(&stored)?;
    if locator.definition != *definition {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    if stored.state == StructureIntakeState::Pending {
        return Ok(None);
    }
    let cancel = std::sync::atomic::AtomicBool::new(false);
    let execution = StructureIntakeExecution {
        connection,
        case_root,
        active_case_id,
        definition,
        owner_id: stored
            .owner_id
            .as_deref()
            .ok_or(StructureIntakeServiceError::IncompleteResult)?,
        cancel: &cancel,
        deadline_unix_ms: None,
        validate_publication: None,
    };
    registration::validate_case_directory(&execution)?;
    Ok(Some(terminal_result(&execution, &stored, &locator)?))
}

pub(super) fn require_owner(
    execution: &StructureIntakeExecution<'_>,
) -> Result<(), StructureIntakeServiceError> {
    let (stored, _) = authorized_record(execution)?;
    if stored.state != StructureIntakeState::Pending
        || stored.owner_id.as_deref() != Some(execution.owner_id)
    {
        return Err(StructureIntakeServiceError::LostOwner);
    }
    Ok(())
}

fn scan(
    execution: &StructureIntakeExecution<'_>,
    locator: &IntakeLocator,
) -> Result<(rusqlite::Connection, capture::CapturedIntake), StructureIntakeServiceError> {
    evidence_core::reader::check_read_control(execution.cancel, execution.deadline_unix_ms)
        .map_err(capture::input_io)?;
    locator.validate_metadata_snapshot()?;
    let control = registration::open(execution, locator)?;
    let baseline = registration::revision_baseline(execution.connection, locator)?;
    let captured = capture::capture(locator, baseline, execution.cancel)?;
    Ok((control, captured))
}

pub(super) fn record_input_failure(
    execution: &StructureIntakeExecution<'_>,
    error: StructureIntakeServiceError,
) -> Result<StructureBootstrapResult, StructureIntakeServiceError> {
    let failure = match error {
        StructureIntakeServiceError::Input(failure) => failure,
        StructureIntakeServiceError::UnsupportedSource { .. } => {
            TargetFailure::UnsupportedFeature {
                capability: CapabilityKind::AcquiredBytes,
            }
        }
        StructureIntakeServiceError::SourceCollision => TargetFailure::Conflicted {
            reason: ConflictReason::MemberIdentity,
        },
        error => return Err(error),
    };
    require_owner(execution)?;
    let input = &execution.definition.input;
    StructureIntakeRepo::new(execution.connection).fail(
        &input.case_id,
        &input.ticket_id,
        execution.owner_id,
        &failure,
    )?;
    Ok(StructureBootstrapResult::Failed {
        definition: execution.definition.clone(),
        failure,
    })
}

pub(super) fn validate_execution(
    execution: &StructureIntakeExecution<'_>,
) -> Result<(), StructureIntakeServiceError> {
    if !execution.connection.is_autocommit() {
        return Err(StructureIntakeServiceError::ActiveTransaction);
    }
    execution.definition.validate()?;
    if execution.active_case_id.0 != execution.definition.input.case_id {
        return Err(StructureIntakeServiceError::CaseMismatch);
    }
    if execution.owner_id.trim().is_empty()
        || execution.owner_id.len() > 1024
        || execution.owner_id.chars().any(char::is_control)
    {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    Ok(())
}

pub(super) fn authorized_record(
    execution: &StructureIntakeExecution<'_>,
) -> Result<(StructureIntakeRecord, IntakeLocator), StructureIntakeServiceError> {
    let input = &execution.definition.input;
    let stored = StructureIntakeRepo::new(execution.connection)
        .find(&input.case_id, &input.ticket_id)?
        .ok_or(StructureIntakeServiceError::InvalidAuthorization)?;
    let locator = IntakeLocator::from_record(&stored)?;
    if locator.definition != *execution.definition {
        return Err(StructureIntakeServiceError::InvalidAuthorization);
    }
    Ok((stored, locator))
}

fn terminal_result(
    execution: &StructureIntakeExecution<'_>,
    stored: &StructureIntakeRecord,
    locator: &IntakeLocator,
) -> Result<StructureBootstrapResult, StructureIntakeServiceError> {
    match stored.state {
        StructureIntakeState::Pending | StructureIntakeState::Frozen => {
            Err(StructureIntakeServiceError::IncompleteResult)
        }
        StructureIntakeState::Failed => Ok(StructureBootstrapResult::Failed {
            definition: execution.definition.clone(),
            failure: stored
                .failure
                .clone()
                .ok_or(StructureIntakeServiceError::IncompleteResult)?,
        }),
        StructureIntakeState::Observed => {
            let id = DataSourceId(execution.definition.input.source_id.clone());
            let control = source_kernel::source_db::open_registered_source_db_read_only(
                execution.connection,
                execution.case_root,
                &id,
            )?;
            persistence::require_definition(&control, locator)?;
            let receipt = persistence::load_observation_receipt(&control, execution.definition)?;
            let content =
                persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo::new(
                    execution.connection,
                )
                .find_revision(&receipt.capture.source)?;
            if stored.capture.as_ref() != Some(&receipt.capture)
                || stored.owner_id.as_deref() != Some(receipt.owner_id.as_str())
                || content.as_ref() != Some(&receipt.content)
            {
                return Err(StructureIntakeServiceError::IncompleteResult);
            }
            Ok(StructureBootstrapResult::Observed {
                receipt: Box::new(receipt),
            })
        }
    }
}
