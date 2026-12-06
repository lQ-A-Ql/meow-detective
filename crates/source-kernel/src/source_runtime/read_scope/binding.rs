use domain::structure::{SourceBinding, SourceCaptureRef};
use thiserror::Error;

use super::SourceReadScope;

#[derive(Debug, Error)]
pub enum BindingError {
    #[error("evidence binding does not match the current source scope")]
    Changed,
    #[error("evidence binding is invalid: {0}")]
    Invalid(String),
}

impl transport::ServiceErrorCategory for BindingError {
    fn category(&self) -> transport::ErrorCategory {
        transport::ErrorCategory::Validation
    }

    fn code(&self) -> Option<&'static str> {
        Some("EVIDENCE_BINDING_CHANGED")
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
    SourceBinding::new(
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
    let Some(expected) = expected else {
        return Ok(());
    };
    let current = binding_for_scope(scope);
    if expected.capture != current.capture
        || expected.scope_fingerprint != current.scope_fingerprint
        || expected.generation_identity != current.generation_identity
        || expected.dependencies != current.dependencies
    {
        return Err(BindingError::Changed);
    }
    Ok(())
}
