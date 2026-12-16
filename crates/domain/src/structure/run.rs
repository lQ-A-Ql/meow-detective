mod identity;
mod recovery;
mod request;
mod state;

pub use identity::{RunKey, RunOwner};
pub use recovery::{RunRecoveryCode, RunRecoveryFailure, RunRecoveryStage};
pub use request::{RunRequestEnvelope, MAX_RUN_REQUEST_BYTES};
pub use state::RunState;

pub const MAX_RUN_EVENT_SEQUENCE: u64 = i64::MAX as u64;

#[derive(Debug, thiserror::Error)]
pub enum StructureRunError {
    #[error("structure run identity is invalid: {0}")]
    InvalidIdentity(&'static str),
    #[error("structure run request envelope is invalid")]
    InvalidRequest,
    #[error("structure run request exceeds the storage bound")]
    RequestTooLarge,
    #[error("structure run transition from {from:?} to {to:?} is not allowed")]
    InvalidTransition { from: RunState, to: RunState },
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Canonical(#[from] super::CanonicalIdentityError),
}

pub(super) fn validate_label(value: &str, field: &'static str) -> Result<(), StructureRunError> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(StructureRunError::InvalidIdentity(field));
    }
    Ok(())
}

pub(super) fn validate_digest(value: &str) -> Result<(), StructureRunError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(StructureRunError::InvalidRequest);
    }
    Ok(())
}
