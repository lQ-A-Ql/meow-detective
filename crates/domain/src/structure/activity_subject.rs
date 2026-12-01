use serde::{Deserialize, Serialize};

use super::{
    canonical_identity, canonical_identity_digest, CanonicalIdentityError, CoverageError,
    SourceCaptureRef, TargetCoverage, TargetSelector, TargetSelectorError, ViewModelError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActivitySubject {
    Target { selector: TargetSelector },
    Source { capture: SourceCaptureRef },
}

impl ActivitySubject {
    pub fn identity(&self) -> Result<String, ActivitySubjectError> {
        self.validate()?;
        Ok(match self {
            Self::Target { selector } => selector.identity()?,
            Self::Source { capture } => canonical_identity("source-capture-v1", capture)?,
        })
    }

    pub fn selector_digest(&self) -> Result<String, ActivitySubjectError> {
        self.validate()?;
        Ok(match self {
            Self::Target { selector } => canonical_identity_digest("target-selector-v1", selector)?,
            Self::Source { capture } => canonical_identity_digest("source-capture-v1", capture)?,
        })
    }

    pub fn target(&self) -> Option<&TargetSelector> {
        match self {
            Self::Target { selector } => Some(selector),
            Self::Source { .. } => None,
        }
    }

    pub fn source(&self) -> Option<&SourceCaptureRef> {
        match self {
            Self::Source { capture } => Some(capture),
            Self::Target { .. } => None,
        }
    }

    pub fn validate(&self) -> Result<(), ActivitySubjectError> {
        match self {
            Self::Target { selector } => selector.validate()?,
            Self::Source { capture } => capture.validate()?,
        }
        Ok(())
    }

    pub fn validate_coverage(
        &self,
        coverage: Option<&TargetCoverage>,
    ) -> Result<(), ActivitySubjectError> {
        self.validate()?;
        match (self, coverage) {
            (Self::Target { .. }, Some(coverage)) => {
                coverage.validate()?;
                if coverage.has_proven_portion()? {
                    return Err(ActivitySubjectError::Coverage);
                }
            }
            (Self::Source { .. }, None) => {}
            _ => return Err(ActivitySubjectError::Coverage),
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ActivitySubjectError {
    #[error(transparent)]
    Identity(#[from] CanonicalIdentityError),
    #[error(transparent)]
    Target(#[from] TargetSelectorError),
    #[error(transparent)]
    Source(#[from] ViewModelError),
    #[error(transparent)]
    InvalidCoverage(#[from] CoverageError),
    #[error("activity coverage does not match its subject")]
    Coverage,
}
