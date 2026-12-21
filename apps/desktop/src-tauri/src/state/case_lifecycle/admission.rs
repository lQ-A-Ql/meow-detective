use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::Duration,
};

use tokio::sync::{OwnedMutexGuard, OwnedRwLockWriteGuard};
use transport::CommandError;

use super::transition::{active_case_identity, same_path, ActiveCaseIdentity};
use crate::state::AppState;

pub(crate) enum Retirement<'a> {
    Active,
    Case(&'a ActiveCaseIdentity),
    Path(&'a Path),
    Source(&'a ActiveCaseIdentity, &'a str),
}

pub(crate) struct CaseLifecycleAccess {
    _owner: Arc<TransitionOwnership>,
    _exclusive: OwnedRwLockWriteGuard<()>,
}

struct TransitionOwnership {
    _owner: OwnedMutexGuard<()>,
    state: AppState,
    previous: Option<ActiveCaseIdentity>,
    source: Option<String>,
    source_deleted: AtomicBool,
}

impl CaseLifecycleAccess {
    pub(super) fn mark_source_deleted(&self) {
        self._owner.source_deleted.store(true, Ordering::Release);
    }
}

impl std::fmt::Debug for CaseLifecycleAccess {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("CaseLifecycleAccess")
            .finish_non_exhaustive()
    }
}

impl Drop for TransitionOwnership {
    fn drop(&mut self) {
        let Some(previous) = &self.previous else {
            return;
        };
        let identity = match active_case_identity(&self.state) {
            Ok(identity) => identity,
            Err(error) => {
                tracing::error!(%error, "Failed to read active case during lifecycle release");
                return;
            }
        };
        if identity.as_ref() == Some(previous) {
            if let Some(source) = &self.source {
                if !self.source_deleted.load(Ordering::Acquire) {
                    self.state
                        .task_manager
                        .reactivate_source(&previous.case_id, source);
                }
            } else {
                self.state.task_manager.reactivate_case(&previous.case_id);
            }
        }
    }
}

pub(crate) async fn begin(
    state: &AppState,
    retirement: Retirement<'_>,
) -> Result<Arc<CaseLifecycleAccess>, CommandError> {
    let owner = state.case_transition_owner.clone().lock_owned().await;
    begin_owned(state, retirement, owner).await
}

pub(crate) enum OpenAdmission {
    Current(domain::CaseMeta),
    Transition(Arc<CaseLifecycleAccess>),
}

pub(crate) async fn open(state: &AppState, root: &Path) -> Result<OpenAdmission, CommandError> {
    let owner = state.case_transition_owner.clone().lock_owned().await;
    if let Some(current) = super::open::current_case_summary(state, root)? {
        return Ok(OpenAdmission::Current(current));
    }
    begin_owned(state, Retirement::Active, owner)
        .await
        .map(OpenAdmission::Transition)
}

async fn begin_owned(
    state: &AppState,
    retirement: Retirement<'_>,
    owner: OwnedMutexGuard<()>,
) -> Result<Arc<CaseLifecycleAccess>, CommandError> {
    let previous = active_case_identity(state)?;
    let (retired, source) = match retirement {
        Retirement::Active => (previous.clone(), None),
        Retirement::Path(root) => (
            previous
                .clone()
                .filter(|identity| same_path(&identity.case_root, root)),
            None,
        ),
        Retirement::Case(expected) | Retirement::Source(expected, _) => {
            if previous.as_ref() != Some(expected) {
                return Err(CommandError::conflict("Case context changed"));
            }
            let source = match retirement {
                Retirement::Source(_, source) => Some(source.to_owned()),
                _ => None,
            };
            (previous.clone(), source)
        }
    };
    let ownership = Arc::new(TransitionOwnership {
        _owner: owner,
        state: state.clone(),
        previous: retired,
        source,
        source_deleted: AtomicBool::new(false),
    });
    let worker_owner = ownership.clone();
    let drain = tauri::async_runtime::spawn_blocking(move || {
        let worker = &worker_owner.state;
        if let Some(previous) = &worker_owner.previous {
            match &worker_owner.source {
                Some(source) => super::drain::drain_source_tasks(
                    worker,
                    &previous.case_id,
                    source,
                    Duration::from_secs(30),
                )?,
                None => {
                    worker
                        .task_manager
                        .retire_case_and_drain(&previous.case_id, Duration::from_secs(30));
                    if worker.task_manager.task_count_for_case(&previous.case_id) != 0 {
                        return Err(CommandError::timeout("Timed out waiting for case tasks"));
                    }
                }
            }
        }
        Ok::<_, CommandError>(())
    });
    let (exclusive, drained) = tokio::join!(
        tokio::time::timeout(
            Duration::from_secs(30),
            state.case_lifecycle.clone().write_owned()
        ),
        drain,
    );
    let exclusive = exclusive
        .map_err(|_| CommandError::timeout("Timed out waiting for active case operations"))?;
    drained.map_err(CommandError::from_join_error)??;
    if active_case_identity(state)? != previous {
        return Err(CommandError::conflict("Case context changed"));
    }
    Ok(Arc::new(CaseLifecycleAccess {
        _exclusive: exclusive,
        _owner: ownership,
    }))
}

#[cfg(test)]
#[path = "../../../tests/unit/state/case_lifecycle_admission.rs"]
mod tests;
