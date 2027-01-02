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
    Retried,
    Advanced,
    Complete,
}

pub(super) enum AdmittedAdvance {
    Deferred,
    Expired,
    Advanced,
    Complete,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn drain_for_coordinator(
    start: &mut RuntimeStart<'_>,
    readiness: &mut super::readiness::Readiness,
    resources: &super::run_resources::RunResources,
    key: &str,
    stage: &'static str,
    recovered: &mut RecoveredLineage,
    session: &mut persistence_sqlite::repositories::ProjectionSession,
    namespace_writer_outstanding: bool,
    allow_resident_target_bypass: bool,
) -> Result<AdmittedAdvance, RuntimeError> {
    let _bypass =
        allow_resident_target_bypass.then(source_kernel::resources::bypass_resident_target);
    match drain_page(start, recovered, session, namespace_writer_outstanding)? {
        PageAdvance::Busy => {
            let version = resources.pool().changes().version();
            readiness.defer_admission(key, stage, version);
            if readiness.admission_expired(key) {
                readiness.log_admission_timeout(key);
                Ok(AdmittedAdvance::Expired)
            } else {
                tracing::debug!(
                    work_key = %key,
                    stage,
                    resource_version = version,
                    "Archive publication waiting for resource admission"
                );
                Ok(AdmittedAdvance::Deferred)
            }
        }
        PageAdvance::PrefetchPending | PageAdvance::WriterPending | PageAdvance::Retried => {
            Ok(AdmittedAdvance::Deferred)
        }
        PageAdvance::Advanced => {
            readiness.clear_admission_wait(key);
            Ok(AdmittedAdvance::Advanced)
        }
        PageAdvance::Complete => {
            readiness.clear_admission_wait(key);
            Ok(AdmittedAdvance::Complete)
        }
    }
}

pub(super) fn drain_page(
    start: &mut RuntimeStart<'_>,
    recovered: &mut RecoveredLineage,
    session: &mut persistence_sqlite::repositories::ProjectionSession,
    namespace_writer_outstanding: bool,
) -> Result<PageAdvance, RuntimeError> {
    crate::postprocess_timing::measure_with_outcome(
        "lineagePublishTurn",
        || {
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
                Ok(report) if report.waiting_for_writer => Ok(PageAdvance::WriterPending),
                Ok(report) if report.retried => Ok(PageAdvance::Retried),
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
            Ok(PageAdvance::Retried) => "retried",
            Err(_) => "error",
        },
    )
}

impl<'case> super::coordinator::Coordinator<'case> {
    pub(super) fn advance_publication(
        &mut self,
        pending: &mut Option<Box<super::completion_fence::PendingPublication>>,
        namespace_writer_outstanding: bool,
        allow_resident_target_bypass: bool,
    ) -> Result<
        (
            bool,
            Option<Box<super::investigation_task::PendingInvestigation>>,
        ),
        RuntimeError,
    > {
        let publication = pending.as_mut().ok_or(RuntimeError::InvalidOutput)?;
        let _scope = publication.permit.pool().enter();
        if let Some(lineage) = &mut publication.lineage {
            let step = drain_for_coordinator(
                &mut self.start,
                &mut self.readiness,
                &self.resources,
                &publication.key,
                "publication",
                lineage,
                &mut self.projection,
                namespace_writer_outstanding,
                allow_resident_target_bypass,
            );
            match step {
                Ok(AdmittedAdvance::Deferred) => return Ok((false, None)),
                Ok(AdmittedAdvance::Advanced) => return Ok((true, None)),
                Ok(AdmittedAdvance::Complete) => {}
                Ok(AdmittedAdvance::Expired) => {
                    let publication = pending.take().ok_or(RuntimeError::InvalidOutput)?;
                    self.withhold_output(
                        &publication.key,
                        domain::structure::TargetFailure::DeadlineExceeded,
                    );
                    return Ok((true, None));
                }
                Err(RuntimeError::Target(failure)) => {
                    let publication = pending.take().ok_or(RuntimeError::InvalidOutput)?;
                    self.withhold_output(&publication.key, failure);
                    return Ok((true, None));
                }
                Err(error) => return Err(error),
            }
        }
        let super::completion_fence::PendingPublication {
            key,
            output,
            lineage,
            permit,
        } = *pending.take().ok_or(RuntimeError::InvalidOutput)?;
        let investigation = if self.release_output(&key, output)? {
            lineage
                .and_then(evidence_lineage::RecoveredLineage::into_investigation)
                .map(|lineage| {
                    Box::new(super::investigation_task::PendingInvestigation::new(
                        lineage, permit,
                    ))
                })
        } else {
            None
        };
        Ok((true, investigation))
    }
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
