use persistence_sqlite::repositories::structure_run_repo::{RunCheckpoint, StructureRunRepo};
use rusqlite::Transaction;

use crate::evidence_lineage::{self, LineagePublicationError, PreparedLineage};

use super::{ActivityDefinition, ActivityOutput, RuntimeError, RuntimeStart};

pub(super) fn recover(start: &RuntimeStart<'_>) -> Result<(), RuntimeError> {
    let recovered = evidence_lineage::recover_pending_for_run(
        start.connection,
        start.case_root,
        start.owner,
        &start.request.resource_policy,
        start.cancel,
    )?;
    if recovered.unavailable_intents != 0 {
        tracing::warn!(
            unavailable_intents = recovered.unavailable_intents,
            "Historical lineage inputs are unavailable"
        );
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_output(
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    owner: &domain::structure::RunOwner,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    policy: &domain::structure::StructureResourcePolicy,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<Option<PreparedLineage>, RuntimeError> {
    if matches!(output.proof.as_ref(), super::ActivityProof::Snapshot(_))
        && output.native.is_none()
        && output.analysis.is_none()
    {
        return Ok(None);
    }
    Ok(Some(
        evidence_lineage::prepare(connection, root, owner, activity, output, policy, cancel)
            .map_err(classify)?,
    ))
}

pub(super) fn checkpoint(prepared: &PreparedLineage) -> Result<RunCheckpoint, RuntimeError> {
    let lineage = prepared.checkpoint()?;
    Ok(RunCheckpoint {
        checkpoint_id: format!("lineage:{}", lineage.intent_id),
        payload: serde_json::to_value(lineage)?,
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
    evidence_lineage::stage_in_transaction(transaction, start.owner, activity, output, prepared)?;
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
            start.owner,
            key,
            &checkpoint(prepared)?,
        )?;
    }
    Ok(())
}

pub(super) fn drain_page<'connection>(
    start: &RuntimeStart<'connection>,
    prepared: &mut Option<crate::evidence_lineage::RecoveredLineage>,
    validation: &mut Option<
        persistence_sqlite::repositories::evidence_lineage_repo::ProjectionExecutionCache<
            'connection,
        >,
    >,
) -> Result<bool, RuntimeError> {
    let Some(recovered) = prepared else {
        return Ok(true);
    };
    let report = match evidence_lineage::drain_cached(
        start.connection,
        recovered,
        &start.owner.owner_id,
        &start.request.resource_policy,
        start.cancel,
        Some(1),
        validation,
    ) {
        Ok(report) => report,
        Err(LineagePublicationError::Database(error)) if recovered.is_investigation() => {
            recovered.finish_investigation_failure(start.connection)?;
            tracing::warn!(%error, "Investigation projection remains pending recovery");
            return Ok(true);
        }
        Err(error) => return Err(classify(error)),
    };
    Ok(report.complete && !recovered.begin_investigation())
}

fn classify(error: LineagePublicationError) -> RuntimeError {
    match error {
        LineagePublicationError::Io(error) => super::proof_state::classify(error),
        LineagePublicationError::Resource(error) => super::proof_state::classify(error.into_io()),
        LineagePublicationError::AnalysisStorage(error) => {
            match super::proof_state::analysis_failure(&error) {
                Some(failure) => RuntimeError::Target(failure),
                None => RuntimeError::Lineage(LineagePublicationError::AnalysisStorage(error)),
            }
        }
        error => RuntimeError::Lineage(error),
    }
}
