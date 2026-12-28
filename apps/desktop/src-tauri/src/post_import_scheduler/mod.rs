//! Desktop event adapter for application-owned post-import processing.

use crate::state::AppState;
use app_services::cases::CaseWriteSession;
use app_services::import as post_import_service;
use app_services::import::ApplicationEvent;
use app_services::import::ApplicationEventSink;
use app_services::import::PostImportRuntime;
use domain::CaseId;
use std::{path::Path, sync::Arc};
use tauri::AppHandle;
use transport::CommandError;

pub(crate) use post_import_service::{
    ExecutableCapability as QueuedCapability, RetryOutcome as Admission,
};

struct DesktopCapabilityEvents(AppHandle);
impl ApplicationEventSink for DesktopCapabilityEvents {
    fn emit(&self, event: &ApplicationEvent) -> std::io::Result<()> {
        crate::events::event_bridge::emit_event(&self.0, crate::events::codec::application(event))
            .map_err(std::io::Error::other)
    }
}

pub(crate) fn runtime(state: &AppState, app: Option<&AppHandle>) -> PostImportRuntime {
    PostImportRuntime {
        tasks: Arc::clone(state.task_manager()),
        capabilities: Arc::clone(state.structure_run_capabilities()),
        events: app.map(event_sink),
        case_projections: Arc::clone(state.case_projection_requests()),
        active_rebuilds: Arc::clone(state.timeline_rebuilds()),
    }
}

pub(crate) fn event_sink(app: &AppHandle) -> Arc<dyn ApplicationEventSink> {
    Arc::new(DesktopCapabilityEvents(app.clone()))
}

pub(crate) fn enqueue_case_pending(
    state: &AppState,
    app: Option<&AppHandle>,
    connection: &mut CaseWriteSession,
    case: &str,
    root: &Path,
) -> Result<usize, CommandError> {
    post_import_service::enqueue_case_pending(
        &runtime(state, app),
        connection,
        &CaseId(case.into()),
        root,
    )
    .map_err(CommandError::from_typed_service_error)
}

pub(crate) fn retry_admission(
    state: &AppState,
    app: Option<&AppHandle>,
    connection: &mut CaseWriteSession,
    case: &str,
    root: &Path,
    source: &str,
    kind: QueuedCapability,
) -> Result<Admission, CommandError> {
    post_import_service::retry_capability(
        &runtime(state, app),
        connection,
        &CaseId(case.into()),
        root,
        source,
        kind,
    )
    .map_err(CommandError::from_typed_service_error)
}

pub(crate) fn cancel_source(
    state: &AppState,
    app: Option<&AppHandle>,
    connection: &mut CaseWriteSession,
    case: &str,
    root: &Path,
    source: &str,
    kind: QueuedCapability,
) -> Result<bool, CommandError> {
    post_import_service::cancel_capability(
        &runtime(state, app),
        connection,
        &CaseId(case.into()),
        root,
        source,
        kind,
    )
    .map_err(CommandError::from_typed_service_error)
}
