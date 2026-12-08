use domain::structure::{SourceBinding, SourceCaptureRef};
use thiserror::Error;

use super::SourceReadScope;

#[derive(Debug, Error)]
pub enum BindingError {
    #[error("evidence binding does not match the current source scope")]
    Changed,
    #[error("evidence source scope validation failed: {0}")]
    Scope(#[source] std::io::Error),
}

impl domain::error::ServiceErrorCategory for BindingError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Changed => domain::error::ErrorCategory::Validation,
            Self::Scope(error)
                if error.get_ref().is_some_and(|source| {
                    source.is::<crate::source_runtime::SourceInvalidated>()
                }) =>
            {
                domain::error::ErrorCategory::Validation
            }
            Self::Scope(_) => domain::error::ErrorCategory::Io,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self.category() {
            domain::error::ErrorCategory::Validation => Some("EVIDENCE_BINDING_CHANGED"),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        Some(true)
    }
}

/// Derive the portable identity of an established read scope.
pub fn binding_for_scope(scope: &SourceReadScope) -> SourceBinding {
    let source = scope.source().clone();
    let capture = SourceCaptureRef::new(source, scope.0.acquisition_id.clone())
        .expect("a read scope always owns a non-zero source revision");
    SourceBinding::from_canonical(
        capture,
        scope.fingerprint().to_owned(),
        scope.generation_identity().to_owned(),
        scope.dependencies().to_vec(),
    )
    .expect("a read scope always carries a canonical binding")
}

pub fn require_match(
    scope: &SourceReadScope,
    expected: Option<&SourceBinding>,
) -> Result<(), BindingError> {
    scope.validate_full().map_err(BindingError::Scope)?;
    let Some(expected) = expected else {
        return Ok(());
    };
    if expected.capture().source != *scope.source()
        || expected.capture().acquisition_id != scope.0.acquisition_id
        || expected.scope_fingerprint() != scope.fingerprint()
        || expected.generation_identity() != scope.generation_identity()
        || expected.dependencies() != scope.dependencies()
    {
        return Err(BindingError::Changed);
    }
    Ok(())
}

pub fn require_generation(
    scope: &SourceReadScope,
    expected: &domain::evidence_lineage::GenerationRef,
) -> Result<(), BindingError> {
    scope.validate_full().map_err(BindingError::Scope)?;
    if expected.source_revision() != scope.source()
        || expected.generation() != scope.generation_identity()
    {
        return Err(BindingError::Changed);
    }
    Ok(())
}

pub fn catalog_generation(
    source: &domain::structure::SourceRevisionRef,
    native: &persistence_source::runtime::ReadOnlySourceStorageHandle,
) -> std::io::Result<domain::evidence_lineage::GenerationRef> {
    domain::evidence_lineage::GenerationRef::new(
        source.clone(),
        super::snapshot::manifest_identity(native, &source.source_id)?,
    )
    .map_err(std::io::Error::other)
}
