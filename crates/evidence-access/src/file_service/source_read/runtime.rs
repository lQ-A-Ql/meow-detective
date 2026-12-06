use super::{DerivedRbdRuntime, SourceReadContext};
use crate::file_service::FileServiceError;
use source_kernel::source_runtime::read_scope::SourceReadScope;
use std::sync::Arc;

impl SourceReadContext<'_> {
    pub(crate) fn for_bounded_read(mut self) -> Self {
        self.state.bounded_readers = true;
        self
    }

    pub fn with_read_scope(mut self, scope: SourceReadScope) -> Result<Self, FileServiceError> {
        if scope.source().case_id != self.case_id.0
            || scope.source().source_id != self.data_source_id.0
        {
            return Err(FileServiceError::security(
                "read scope belongs to another source or case",
            ));
        }
        scope.validate_cached()?;
        self.state.read_scope = Some(scope);
        Ok(self)
    }

    pub fn with_derived_rbd_runtime(
        self,
        runtime: Arc<DerivedRbdRuntime>,
    ) -> Result<Self, FileServiceError> {
        let mut context = self.with_read_scope(runtime.read_scope().clone())?;
        context.state.derived_runtime = Some(runtime);
        Ok(context)
    }
}
