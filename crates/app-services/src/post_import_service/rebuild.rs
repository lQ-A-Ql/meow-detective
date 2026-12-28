use super::{ExecutableCapability, PostImportError, PostImportRuntime};
use crate::timeline_service::TimelineServiceError;
use domain::timeline::query::{TimelineProjectionState, TimelineProjectionStatus};
use domain::{CaseId, DataSourceId};
use std::collections::HashSet;
use std::collections::VecDeque;
use std::path::Path;
use std::sync::Mutex;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc, Arc,
};
use std::time::Duration;

type ActiveRebuildSet = Mutex<HashSet<(String, Option<String>)>>;

#[derive(Default)]
pub struct TimelineRebuildTracker {
    active: ActiveRebuildSet,
}

impl TimelineRebuildTracker {
    /// Acquire the per-(case, source) rebuild single-flight lease without running a
    /// rebuild. The returned guard releases the lease on drop.
    pub(crate) fn acquire(
        self: &Arc<Self>,
        case_id: &CaseId,
        source_id: Option<&DataSourceId>,
    ) -> Result<RebuildGuard, TimelineServiceError> {
        let key = (case_id.0.clone(), source_id.map(|id| id.0.clone()));
        let mut locked = self
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if locked.iter().any(|(case, source)| {
            case == &key.0 && (source.is_none() || key.1.is_none() || source == &key.1)
        }) {
            return Err(TimelineServiceError::RebuildInProgress { source_id: key.1 });
        }
        locked.insert(key.clone());
        Ok(RebuildGuard {
            tracker: Arc::clone(self),
            key,
        })
    }
}

pub(crate) struct RebuildGuard {
    tracker: Arc<TimelineRebuildTracker>,
    key: (String, Option<String>),
}

impl Drop for RebuildGuard {
    fn drop(&mut self) {
        let mut locked = self
            .tracker
            .active
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        locked.remove(&self.key);
    }
}

pub fn rebuild_timeline(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    target: Option<&str>,
) -> Result<TimelineProjectionStatus, PostImportError> {
    let target_id = target.map(|source| DataSourceId(source.to_owned()));
    let _guard = runtime.active_rebuilds.acquire(case, target_id.as_ref())?;
    let worker_runtime = runtime.clone();
    let worker_case = case.clone();
    let worker_root = root.to_owned();
    let worker_target = target.map(str::to_owned);
    let task_id = format!("timeline-batch:{}:{}", case.0, uuid::Uuid::new_v4());
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    let (sender, receiver) = mpsc::sync_channel(1);
    runtime.tasks.spawn_scoped(
        task_id.clone(),
        source_kernel::task_runtime::TaskScope::case(
            &case.0,
            format!("{}{}|manual", super::CAPABILITY_TASK_GROUP_PREFIX, case.0),
        ),
        Arc::clone(&cancel),
        move || {
            let result = rebuild_sources(
                &worker_runtime,
                &worker_case,
                &worker_root,
                worker_target.as_deref(),
                &worker_cancel,
            );
            let completed = result
                .as_ref()
                .map(|_| ())
                .map_err(|error| error.to_string());
            sender.send(result).map_err(|error| error.to_string())?;
            completed
        },
    )?;
    let result = receiver.recv().map_err(|_| PostImportError::Interrupted)?;
    while runtime.tasks.is_running(&task_id) {
        runtime
            .tasks
            .wait_task(&task_id, Duration::from_millis(250));
    }
    runtime.tasks.wait_for_group_prefix(
        &case.0,
        crate::case_projection_service::CASE_PROJECTION_TASK_GROUP_PREFIX,
        &cancel,
    )?;
    result
}

fn rebuild_sources(
    runtime: &PostImportRuntime,
    case: &CaseId,
    root: &Path,
    target: Option<&str>,
    cancel: &AtomicBool,
) -> Result<TimelineProjectionStatus, PostImportError> {
    let mut conn = source_kernel::source_db::open_existing_case_db(
        &source_kernel::source_db::case_db_path(root),
    )?;
    let status = projection_status(&conn, root, case)?;
    let sources = match target {
        Some(source) => vec![source.to_owned()],
        None => status
            .sources
            .into_iter()
            .filter(|source| source.state != TimelineProjectionState::Complete)
            .map(|source| source.data_source_id)
            .collect(),
    };
    let mut pending = VecDeque::new();
    let capacity = source_kernel::resources::default_cpu_budget();
    for source in sources {
        if cancel.load(Ordering::Acquire) {
            return Err(PostImportError::Cancelled);
        }
        if pending.len() == capacity {
            let run = pending.pop_front().expect("timeline batch is at capacity");
            super::waiting::wait(runtime, &mut conn, root, &run, cancel)?;
        }
        pending.push_back(super::queue::request(
            runtime,
            &mut conn,
            case,
            root,
            &source,
            ExecutableCapability::Timeline,
        )?);
    }
    for run in pending {
        super::waiting::wait(runtime, &mut conn, root, &run, cancel)?;
    }
    projection_status(&conn, root, case)
}

fn projection_status(
    conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    case: &CaseId,
) -> Result<TimelineProjectionStatus, PostImportError> {
    crate::timeline_service::get_timeline_projection_status(conn, root, case)
        .map_err(|error| persistence_sqlite::DbError::System(error.to_string()).into())
}

#[cfg(test)]
#[path = "../../tests/unit/timeline_rebuild_guard.rs"]
mod tests;
