use super::types::MemberCoordinator;
use tauri::Manager;
use transport::CommandError;

impl MemberCoordinator<'_, '_> {
    pub(super) fn schedule_source_processing(&self) -> Result<(), CommandError> {
        let (Some(tasks), Some(app)) = (self.task_manager.as_ref(), self.app) else {
            return Ok(());
        };
        let state = app.state::<crate::state::AppState>();
        let mut runtime = crate::post_import_scheduler::runtime(state.inner(), Some(app));
        runtime.tasks = std::sync::Arc::clone(tasks);
        app_services::post_import_service::enqueue_case_pending(
            &runtime,
            &self.job.case_id,
            &self.job.case_root,
        )
        .map_err(CommandError::from_typed_service_error)?;
        Ok(())
    }
}
