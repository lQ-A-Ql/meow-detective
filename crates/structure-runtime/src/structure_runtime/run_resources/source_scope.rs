use std::path::Path;

use domain::structure::SourceRevisionRef;
use evidence_access::structure_access::{acquire_registered_scope, TargetAccessError};
use source_kernel::source_runtime::read_scope::SourceReadScope;

impl super::RunResources {
    pub(in crate::structure_runtime) fn analysis_scope(
        &self,
        root: &Path,
        source: &SourceRevisionRef,
    ) -> std::io::Result<SourceReadScope> {
        let key = (
            source.case_id.clone(),
            source.source_id.clone(),
            source.revision,
        );
        let mut scopes = self
            .analysis_scopes
            .lock()
            .expect("run analysis scope cache poisoned");
        if let Some(scope) = scopes.get(&key) {
            scope.validate_cached()?;
            return Ok(scope.clone());
        }
        let _resource_scope = self.enter();
        let scope = source_kernel::source_runtime::snapshot_analysis::acquire_published_scope(
            root, source,
        )?;
        scopes.insert(key, scope.clone());
        Ok(scope)
    }

    pub(in crate::structure_runtime) fn source_scope(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        source: &SourceRevisionRef,
    ) -> Result<SourceReadScope, TargetAccessError> {
        let key = (
            source.case_id.clone(),
            source.source_id.clone(),
            source.revision,
        );
        let mut scopes = self
            .source_scopes
            .lock()
            .expect("run source scope cache poisoned");
        if let Some(scope) = scopes.get(&key) {
            scope.validate_cached()?;
            return Ok(scope.clone());
        }
        let _resource_scope = self.enter();
        let scope = acquire_registered_scope(connection, root, source)?;
        scopes.insert(key, scope.clone());
        Ok(scope)
    }
}
