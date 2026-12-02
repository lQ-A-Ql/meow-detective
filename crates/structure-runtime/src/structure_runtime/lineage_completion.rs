use persistence_sqlite::repositories::structure_run_repo::{RunCheckpoint, StructureRunRepo};
use rusqlite::Transaction;

use crate::evidence_lineage::{self, PreparedLineage};

use super::{ActivityDefinition, ActivityOutput, RuntimeError, RuntimeStart};

pub(super) fn recover(start: &RuntimeStart<'_>) -> Result<(), RuntimeError> {
    evidence_lineage::recover_pending_for_run(
        start.connection,
        start.case_root,
        &super::persistence::owner(start)?,
        &start.request.resource_policy,
        start.cancel,
    )?;
    Ok(())
}

pub(super) fn prepare(
    start: &RuntimeStart<'_>,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
) -> Result<Option<PreparedLineage>, RuntimeError> {
    if matches!(output.proof.as_ref(), super::ActivityProof::Snapshot(_))
        && output.native.is_none()
        && output.analysis.is_none()
    {
        return Ok(None);
    }
    let owner = super::persistence::owner(start)?;
    Ok(Some(
        evidence_lineage::prepare(
            start.connection,
            start.case_root,
            &owner,
            activity,
            output,
            &start.request.resource_policy,
            start.cancel,
        )
        .map_err(|error| match error {
            evidence_lineage::LineagePublicationError::Io(error) => {
                super::proof_state::classify(error)
            }
            error => RuntimeError::Lineage(error),
        })?,
    ))
}

pub(super) fn checkpoint(prepared: &PreparedLineage) -> Result<RunCheckpoint, RuntimeError> {
    let lineage = prepared.checkpoint()?;
    Ok(RunCheckpoint {
        checkpoint_id: format!("lineage:{}", lineage.intent_id),
        payload: serde_json::to_value(lineage).map_err(|_| RuntimeError::InvalidOutput)?,
    })
}

pub(super) fn stage(
    start: &RuntimeStart<'_>,
    transaction: &Transaction<'_>,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    prepared: Option<&PreparedLineage>,
) -> Result<(), RuntimeError> {
    let Some(prepared) = prepared else {
        return Ok(());
    };
    let owner = super::persistence::owner(start)?;
    evidence_lineage::stage_in_transaction(transaction, &owner, activity, output, prepared)?;
    Ok(())
}

pub(super) fn save_checkpoint(
    start: &RuntimeStart<'_>,
    transaction: &Transaction<'_>,
    key: &str,
    prepared: Option<&PreparedLineage>,
) -> Result<(), RuntimeError> {
    if let Some(prepared) = prepared {
        StructureRunRepo::new(transaction).save_checkpoint_in_transaction(
            &super::persistence::owner(start)?,
            key,
            &checkpoint(prepared)?,
        )?;
    }
    Ok(())
}

pub(super) fn drain(
    start: &RuntimeStart<'_>,
    prepared: Option<PreparedLineage>,
) -> Result<(), RuntimeError> {
    let Some(prepared) = prepared else {
        return Ok(());
    };
    let mut recovered = prepared.into_projection(start.case_root)?;
    let report = evidence_lineage::drain(
        start.connection,
        &mut recovered,
        start.owner_id,
        &start.request.resource_policy,
        start.cancel,
        None,
    )?;
    if !report.complete {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}
