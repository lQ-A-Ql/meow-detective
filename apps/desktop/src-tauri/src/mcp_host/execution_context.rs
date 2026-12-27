use super::McpHostRuntime;
use crate::{evidence_task_jobs::TaskRuntime, state::CaseSessionReader};
use std::sync::{Arc, OnceLock};

#[derive(Clone)]
pub(crate) struct HostContext {
    pub cases: CaseSessionReader,
    pub host: Arc<McpHostRuntime>,
    pub tasks: TaskRuntime,
    pub events: Arc<OnceLock<tauri::AppHandle>>,
}
