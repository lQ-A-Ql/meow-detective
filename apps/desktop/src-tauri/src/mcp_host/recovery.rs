use crate::{
    job_admission::{record_failure, Origin},
    state::{ActiveCaseSnapshot, AppState, CaseSessionReader},
};
use app_services::cases::CaseWriteSession;
use std::collections::HashMap;
use transport::CommandError;

/// Owned by one opening session. A failed terminal write must not turn into
/// another execution attempt on the next pass.
#[derive(Default)]
pub(crate) struct PendingDispatches {
    settlements: HashMap<String, String>,
}

impl std::fmt::Debug for PendingDispatches {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PendingDispatches")
            .field("count", &self.settlements.len())
            .finish()
    }
}

impl PendingDispatches {
    pub(crate) fn recover(
        &mut self,
        state: &AppState,
        active: &ActiveCaseSnapshot,
    ) -> Result<(), CommandError> {
        let mut connection = crate::job_admission::open(&active.db_path())?;
        let pending = app_services::tasks::pending_dispatches(&connection, &active.case_id)
            .map_err(CommandError::from_typed_service_error)?;
        self.reconcile(pending, |id, kind, payload, settlement| {
            let job = domain::JobId(id.into());
            if let Some(code) = settlement {
                if record_failure(&mut connection, &active.meta.id, &job, code)? {
                    return Ok(());
                }
            } else if !state.task_manager().is_running(id) {
                recover_one(state, active, &mut connection, id, kind, payload)?;
            }
            // A concurrent registration may have won after the initial check.
            // Its in-memory presence alone does not confirm a committed start.
            confirm_dispatch(&connection, &job)
        })
    }

    fn reconcile(
        &mut self,
        pending: Vec<(String, String, String)>,
        mut handle: impl FnMut(&str, &str, &str, Option<&str>) -> Result<(), CommandError>,
    ) -> Result<(), CommandError> {
        let mut unresolved = 0;
        for (id, kind, payload) in pending {
            if !self.settlements.contains_key(&id) {
                let Err(error) = handle(&id, &kind, &payload, None) else {
                    continue;
                };
                tracing::warn!(task_id=%id,code=%error.code,"MCP dispatch recovery failed");
                if matches!(
                    error.code.as_str(),
                    "DB_BUSY" | "ADMISSION_UNCONFIRMED" | "TIMEOUT"
                ) {
                    unresolved += 1;
                    continue;
                }
                self.settlements.insert(id.clone(), error.code);
            }
            let code = self.settlements.get(&id).map(String::as_str);
            match handle(&id, &kind, &payload, code) {
                Ok(()) => {
                    self.settlements.remove(&id);
                }
                Err(error) => {
                    tracing::error!(task_id=%id,code=%error.code,"Failed to persist MCP dispatch failure");
                    unresolved += 1;
                }
            }
        }
        if unresolved == 0 {
            Ok(())
        } else {
            Err(CommandError::timeout(format!(
                "{unresolved} MCP dispatches still need recovery"
            )))
        }
    }
}

fn confirm_dispatch(
    connection: &CaseWriteSession,
    job: &domain::JobId,
) -> Result<(), CommandError> {
    let snapshot = app_services::tasks::get_job_from_db(connection, job)
        .map_err(|_| CommandError::timeout("Cannot confirm dispatch state"))?;
    if snapshot.status == domain::job_query::JobStatus::Pending {
        return Err(CommandError::timeout("Dispatch admission in progress"));
    }
    Ok(())
}

fn recover_one(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    connection: &mut CaseWriteSession,
    id: &str,
    kind: &str,
    payload: &str,
) -> Result<(), CommandError> {
    match kind {
        "contentIndex" => {
            let plan = app_services::tasks::plan_relaunch(
                &*connection,
                &active.case_root,
                &active.meta.id,
                id,
            )
            .map_err(CommandError::from_typed_service_error)?;
            let app = state
                .app_handle()
                .ok_or_else(|| CommandError::internal("桌面应用句柄尚未初始化"))?;
            crate::evidence_task_jobs::launch_with_origin(
                state.into(),
                app,
                active.clone(),
                plan,
                connection,
                Origin::Recovery,
            )?;
        }
        "Report export" => {
            let request = serde_json::from_str(payload).map_err(|error| {
                CommandError::internal(format!("Persisted report request is invalid: {error}"))
            })?;
            crate::mcp_report_task::start_existing(
                state.task_manager(),
                &active.meta,
                &active.case_root,
                request,
                id.to_owned(),
                connection,
                Origin::Recovery,
            )?;
        }
        _ => {
            return Err(CommandError::internal(
                "MCP task dispatch has an unknown kind",
            ))
        }
    }
    Ok(())
}

/// Leave the lifecycle guard behind while waiting. A later case session owns
/// its own recovery, even when it opens the same case at the same path.
pub(crate) fn defer_settlement(
    cases: CaseSessionReader,
    active: &ActiveCaseSnapshot,
    job: domain::JobId,
) {
    let session = active.session_id.clone();
    let case = active.meta.id.clone();
    let root = active.case_root.clone();
    tauri::async_runtime::spawn(retry_write(cases, session, case, root, job));
}

async fn retry_write(
    cases: CaseSessionReader,
    session: String,
    case: domain::CaseId,
    root: std::path::PathBuf,
    job: domain::JobId,
) {
    for delay in [250, 1000, 3000] {
        tokio::time::sleep(std::time::Duration::from_millis(delay)).await;
        let Ok(Some(snapshot)) = cases.snapshot() else {
            continue;
        };
        if snapshot.session_id != session || snapshot.case_root != root || snapshot.meta.id != case
        {
            return;
        }
        let id = job.clone();
        let result = tauri::async_runtime::spawn_blocking(move || {
            let mut db = crate::job_admission::open(&snapshot.db_path())?;
            record_failure(&mut db, &snapshot.meta.id, &id, "DISPATCH_FAILED")
        })
        .await;
        match result {
            Ok(Ok(_)) => return,
            Ok(Err(error)) if error.code == "DB_BUSY" => continue,
            _ => break,
        }
    }
    tracing::error!(job_id=%job.0,"Could not reconcile pending task in the submitting session");
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_host/recovery.rs"]
mod tests;
