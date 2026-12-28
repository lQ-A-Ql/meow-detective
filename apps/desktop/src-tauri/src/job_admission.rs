//! Register before claiming a Job. Only a committed claim may execute the operation.
use crate::state::{TaskManager, TaskRegistrationError, TaskResult, TaskScope};
use app_services::{
    cases::CaseWriteSession,
    tasks::{self, JobAdmission},
};
use domain::{CaseId, JobId};
use std::{
    sync::{atomic::AtomicBool, mpsc, Arc},
    time::Duration,
};
use transport::CommandError;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Origin {
    Desktop,
    Direct,
    Recovery,
}

#[derive(Clone, Copy)]
pub(crate) enum Kind {
    #[cfg(feature = "mcp")]
    Report,
    Evidence,
}

#[derive(Clone)]
pub(crate) struct Admission {
    pub case: CaseId,
    pub job: JobId,
    pub kind: Kind,
    pub events: Option<tauri::AppHandle>,
    pub origin: Origin,
}

const BUSY_WAIT: Duration = Duration::from_millis(250);
const ACK_WAIT: Duration = Duration::from_secs(2);

pub(crate) fn open(path: &std::path::Path) -> Result<CaseWriteSession, CommandError> {
    CaseWriteSession::open_existing_with_busy_timeout(path, BUSY_WAIT)
        .map_err(CommandError::from_typed_service_error)
}

fn bounded<T>(
    db: &mut CaseWriteSession,
    mut operation: impl FnMut(&mut CaseWriteSession) -> Result<T, CommandError>,
) -> Result<T, CommandError> {
    db.set_busy_timeout(BUSY_WAIT)
        .map_err(CommandError::from_typed_service_error)?;
    let mut result = operation(db);
    for _ in 1..3 {
        if !matches!(&result, Err(e) if e.code == "DB_BUSY") {
            break;
        }
        result = operation(db);
    }
    // This is a dedicated worker or submission session. A committed claim cannot
    // be undone just because restoring the normal wait policy failed.
    if let Err(error) = db.set_busy_timeout(Duration::from_secs(30)) {
        tracing::warn!(%error,"Failed to restore case connection busy timeout");
    }
    result
}

impl Admission {
    fn claim(&self, db: &mut CaseWriteSession) -> Result<JobAdmission, CommandError> {
        bounded(db, |db| {
            match self.kind {
                #[cfg(feature = "mcp")]
                Kind::Report => tasks::start_report_job(db, &self.case, &self.job),
                Kind::Evidence => tasks::start_evidence_job(db, &self.case, &self.job),
            }
            .map_err(CommandError::from_typed_service_error)
        })
    }

    pub fn reject(&self, db: &mut CaseWriteSession, mut error: CommandError) -> CommandError {
        // Recovery owns its batch and distinguishes transient failures from
        // permanent ones. Never remove an unacknowledged worker's pending row.
        if self.origin != Origin::Recovery && error.code != "ADMISSION_UNCONFIRMED" {
            if let Err(write) = record_failure(db, &self.case, &self.job, &error.code) {
                tracing::error!(job_id=%self.job.0, code=%write.code,"Admission failure could not be persisted");
                error = unconfirmed();
                if write.code == "DB_BUSY" {
                    error.code = "DISPATCH_SETTLEMENT_PENDING".into();
                }
            }
        }
        error.details = Some(Box::new(match self.kind {
            #[cfg(feature = "mcp")]
            Kind::Report => serde_json::json!({"jobId":self.job.0}),
            Kind::Evidence => serde_json::json!({"taskId":self.job.0}),
        }));
        error
    }

    pub fn spawn(
        &self,
        manager: &TaskManager,
        scope: TaskScope,
        mut session: CaseWriteSession,
        operation: impl FnOnce(CaseWriteSession, Arc<AtomicBool>) -> TaskResult + Send + 'static,
    ) -> Result<(), CommandError> {
        let (tx, rx) = mpsc::sync_channel(0);
        let token = Arc::new(AtomicBool::new(false));
        let desktop = self.origin == Origin::Desktop;
        let attempt = self.clone();
        let registration =
            manager.spawn_scoped(self.job.0.clone(), scope, token.clone(), move || {
                let decision = attempt.claim(&mut session);
                // Desktop evidence launch is asynchronous, including when another
                // writer holds the case lock. MCP waits only for this short claim.
                let detached = desktop || tx.send(decision.clone()).is_err();
                match decision {
                    Ok(JobAdmission::Started) => operation(session, token),
                    Ok(JobAdmission::Cancelled) => {
                        if let Some(app) = &attempt.events {
                            crate::events::event_bridge::emit_job_cancelled(
                                app,
                                &attempt.case.0,
                                &attempt.job.0,
                                "Cancelled before execution",
                            );
                        }
                        Ok(())
                    }
                    Ok(JobAdmission::AlreadyRunning | JobAdmission::Terminal) => Ok(()),
                    Err(error) => {
                        if detached && attempt.origin != Origin::Recovery {
                            attempt.reject(&mut session, error.clone());
                        }
                        Err(error.code)
                    }
                }
            });
        match registration {
            Err(TaskRegistrationError::DuplicateTaskId(_)) => return Ok(()),
            Err(error) => {
                return Err(CommandError::internal(format!(
                    "Task registration failed: {error}"
                )))
            }
            Ok(()) if desktop => return Ok(()),
            Ok(()) => {}
        }
        rx.recv_timeout(ACK_WAIT)
            .map_err(|_| unconfirmed())?
            .map(|_| ())
    }
}

fn unconfirmed() -> CommandError {
    let mut error =
        CommandError::timeout("Task admission is unconfirmed. Check the original task ID.");
    error.code = "ADMISSION_UNCONFIRMED".into();
    error
}

pub(crate) fn record_failure(
    db: &mut CaseWriteSession,
    case: &CaseId,
    job: &JobId,
    code: &str,
) -> Result<bool, CommandError> {
    bounded(db, |db| {
        tasks::fail_pending_dispatch(db, case, job, code)
            .map_err(CommandError::from_typed_service_error)
    })
}

#[cfg(test)]
#[path = "../tests/unit/job_admission.rs"]
mod tests;
