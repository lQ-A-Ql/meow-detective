use crate::{
    structure::{RunRecoveryFailure, RunReference},
    JobId,
};

/// A committed import request, including recoverable failure of its local preparation.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportAcceptance {
    pub reference: RunReference,
    pub job_id: JobId,
    pub preparation_failure: Option<RunRecoveryFailure>,
}
