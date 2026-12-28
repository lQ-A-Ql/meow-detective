use crate::state::{AppState, TaskManager};
use app_services::{
    analysis::RegistryBrowserRegistry, bitlocker_service::BitLockerUnlockRegistry,
    cases::CaseProjectionRequests, evidence::PreviewRuntimeRegistry,
    import::StructureRunCapabilityPort,
};
use std::sync::Arc;

#[derive(Clone)]
pub(crate) struct TaskRuntime {
    pub manager: Arc<TaskManager>,
    pub capabilities: Arc<StructureRunCapabilityPort>,
    pub case_projections: Arc<CaseProjectionRequests>,
    pub registry: Arc<RegistryBrowserRegistry>,
    pub bitlocker: Arc<BitLockerUnlockRegistry>,
    pub preview: Arc<PreviewRuntimeRegistry>,
}

impl From<&AppState> for TaskRuntime {
    fn from(state: &AppState) -> Self {
        Self {
            manager: state.task_manager().clone(),
            capabilities: state.structure_run_capabilities().clone(),
            case_projections: state.case_projection_requests().clone(),
            registry: state.registry_browser().clone(),
            bitlocker: state.bitlocker_runtime().clone(),
            preview: state.preview_runtime().clone(),
        }
    }
}
