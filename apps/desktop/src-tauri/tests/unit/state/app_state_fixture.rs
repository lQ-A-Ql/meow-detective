use super::AppState;

impl AppState {
    pub(crate) fn clear_test_case(&self) -> Result<(), transport::CommandError> {
        let _access = self.try_case_transition()?;
        self.clear_case_read_pool()?;
        *self.active_case.lock().unwrap() = None;
        Ok(())
    }

    pub(crate) fn set_test_case(&self, active: Option<source_kernel::active_case::ActiveCase>) {
        *self.active_case.lock().unwrap() = active;
        *self.read_pool.lock().unwrap() = None;
    }

    pub(crate) fn test_read_pool_is_initialized(&self) -> bool {
        self.read_pool.lock().unwrap().is_some()
    }

    pub(crate) fn set_test_mcp_settings_path(&mut self, path: std::path::PathBuf) {
        self.mcp_host_settings_path = path;
    }
}
