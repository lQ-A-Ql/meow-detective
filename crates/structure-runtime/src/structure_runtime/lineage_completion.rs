use evidence_lineage::{LineagePublicationError, PreparedLineage, RecoveredLineage};
use persistence_sqlite::repositories::RunCheckpoint;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{ActivityDefinition, ActivityOutput, RuntimeError, RuntimeStart};
use crate::lineage_adapter;

#[allow(clippy::too_many_arguments)]
pub(super) fn prepare_output(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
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
        lineage_adapter::prepare(connection, root, owner, activity, output, policy, cancel)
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
    owner: &domain::structure::RunOwner,
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    prepared: Option<&PreparedLineage>,
) -> Result<(), RuntimeError> {
    let Some(prepared) = prepared else {
        return Ok(());
    };
    lineage_adapter::stage_in_transaction(transaction, owner, activity, output, prepared)?;
    Ok(())
}

pub(super) fn save_checkpoint(
    owner: &domain::structure::RunOwner,
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    key: &str,
    prepared: Option<&PreparedLineage>,
) -> Result<(), RuntimeError> {
    if let Some(prepared) = prepared {
        StructureRunRepo::new(transaction).save_checkpoint_in_transaction(
            owner,
            key,
            &checkpoint(prepared)?,
        )?;
    }
    Ok(())
}

pub(super) enum PageAdvance {
    Busy,
    PrefetchPending,
    WriterPending,
    Advanced,
    Complete,
}

pub(super) fn drain_page(
    start: &mut RuntimeStart<'_>,
    recovered: &mut RecoveredLineage,
    session: &mut persistence_sqlite::repositories::ProjectionSession,
    namespace_writer_outstanding: bool,
) -> Result<PageAdvance, RuntimeError> {
    if namespace_writer_outstanding && recovered.archive_registration_ready() {
        return Ok(PageAdvance::WriterPending);
    }
    crate::postprocess_timing::measure_with_outcome(
        "lineagePublishTurn",
        || {
            let before = recovered.completed_page_count();
            let outcome = recovered.drain_scheduler_turn(
                &mut *start.connection,
                &start.owner.owner_id,
                &start.request.resource_policy,
                start.cancel,
                session,
                namespace_writer_outstanding,
            );
            match outcome {
                Ok(report) if report.complete => Ok(PageAdvance::Complete),
                Ok(report) if report.completed_pages == before => Ok(PageAdvance::WriterPending),
                Ok(_) => Ok(PageAdvance::Advanced),
                Err(LineagePublicationError::PrefetchPending) => Ok(PageAdvance::PrefetchPending),
                Err(error) => {
                    let error = classify(error);
                    if super::proof_state::is_admission_busy(&error) {
                        Ok(PageAdvance::Busy)
                    } else {
                        Err(error)
                    }
                }
            }
        },
        |result| match result {
            Ok(PageAdvance::Advanced) => "advanced",
            Ok(PageAdvance::Complete) => "complete",
            Ok(PageAdvance::Busy) => "deferred_resource",
            Ok(PageAdvance::PrefetchPending) => "deferred_prefetch",
            Ok(PageAdvance::WriterPending) => "deferred_namespace_writer",
            Err(_) => "error",
        },
    )
}

pub(super) fn classify(error: LineagePublicationError) -> RuntimeError {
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
