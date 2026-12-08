use super::{DerivedRbdRuntime, SourceReadContext};
use crate::file_service::FileServiceError;
use source_kernel::source_runtime::read_scope::SourceReadScope;
use std::sync::Arc;

impl SourceReadContext<'_> {
    pub(crate) fn for_bounded_read(mut self) -> Self {
        self.state.bounded_readers = true;
        self
    }

    pub fn require_read_scope(&self, scope: &SourceReadScope) -> Result<(), FileServiceError> {
        self.read_scope.validate_cached()?;
        scope.validate_cached()?;
        if source_kernel::source_runtime::read_scope::binding_for_scope(scope)
            != source_kernel::source_runtime::read_scope::binding_for_scope(&self.read_scope)
        {
            return Err(FileServiceError::security(
                "read scope belongs to another source or case",
            ));
        }
        Ok(())
    }

    pub fn with_derived_rbd_runtime(
        mut self,
        runtime: Arc<DerivedRbdRuntime>,
    ) -> Result<Self, FileServiceError> {
        self.require_read_scope(runtime.read_scope())?;
        self.state.derived_runtime = Some(runtime);
        Ok(self)
    }
}
