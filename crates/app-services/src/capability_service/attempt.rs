use super::CapabilityServiceError;
use domain::capability::{
    CapabilityAttempt, CapabilityKind, CapabilityProgress, CapabilityState, SourceCapability,
};
use domain::structure::RunState;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::StructureRunRepo;

pub(super) fn attach(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_id: &str,
    row: &mut SourceCapability,
) -> Result<(), CapabilityServiceError> {
    let runs = StructureRunRepo::new(connection);
    let run = match row.capability {
        CapabilityKind::Artifacts => runs.find_active_artifact_run(case_id, &row.data_source_id),
        CapabilityKind::Timeline => {
            runs.find_processing_run(case_id, &row.data_source_id, "native-timeline", true)
        }
        CapabilityKind::Search => {
            runs.find_processing_run(case_id, &row.data_source_id, "native-search", true)
        }
        _ => return Ok(()),
    }?;
    let Some(run) = run else {
        return Ok(());
    };
    let job_id =
        run.registration.job_id.as_ref().ok_or_else(|| {
            persistence_sqlite::DbError::System("processing run has no job".into())
        })?;
    let job = JobRepo::new(connection)
        .find_by_id(&domain::JobId(job_id.clone()))?
        .ok_or_else(|| persistence_sqlite::DbError::System("processing job is missing".into()))?;
    row.active_attempt = Some(CapabilityAttempt {
        run_id: run.key().run_id.clone(),
        attempt_id: run.registration.owner.attempt_id,
        state: match run.state {
            RunState::Running => CapabilityState::Running,
            RunState::Queued => CapabilityState::Queued,
            _ => unreachable!("active processing query only returns queued or running runs"),
        },
        progress: Some(CapabilityProgress {
            done: u64::from(job.progress),
            total: Some(100),
            phase: None,
        }),
        detail: Some(job.detail),
    });
    Ok(())
}
