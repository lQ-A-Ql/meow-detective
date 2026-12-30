use serde::{Deserialize, Serialize};

use super::{
    canonical_blake3, canonical_identity, CanonicalIdentityError, CoverageError, InputSetRevision,
    SourceCaptureRef, TargetCoverage, TargetSelector, TargetSelectorError, ViewModelError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum ActivitySubject {
    Target { selector: TargetSelector },
    Source { capture: SourceCaptureRef },
    InputSet { revision: InputSetRevision },
}

impl ActivitySubject {
    pub fn identity(&self) -> Result<String, ActivitySubjectError> {
        self.validate()?;
        Ok(match self {
            Self::Target { selector } => selector.identity()?,
            Self::Source { capture } => canonical_identity("source-capture-v1", capture)?,
            Self::InputSet { revision } => canonical_identity("input-set-revision-v1", revision)?,
        })
    }

    pub fn selector_digest(&self) -> Result<String, ActivitySubjectError> {
        self.validate()?;
        Ok(match self {
            Self::Target { selector } => canonical_blake3("target-selector-v1", selector)?,
            Self::Source { capture } => canonical_blake3("source-capture-v1", capture)?,
            Self::InputSet { revision } => canonical_blake3("input-set-revision-v1", revision)?,
        })
    }

    pub fn target(&self) -> Option<&TargetSelector> {
        match self {
            Self::Target { selector } => Some(selector),
            Self::Source { .. } | Self::InputSet { .. } => None,
        }
    }

    pub fn source(&self) -> Option<&SourceCaptureRef> {
        match self {
            Self::Source { capture } => Some(capture),
            Self::Target { .. } | Self::InputSet { .. } => None,
        }
    }

    pub fn captures(&self) -> impl Iterator<Item = &SourceCaptureRef> {
        let members = match self {
            Self::InputSet { revision } => revision.members(),
            _ => &[],
        };
        self.source()
            .into_iter()
            .chain(members.iter().map(|member| &member.capture))
    }

    pub fn validate(&self) -> Result<(), ActivitySubjectError> {
        match self {
            Self::Target { selector } => selector.validate()?,
            Self::Source { capture } => capture.validate()?,
            Self::InputSet { revision } => revision.validate()?,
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
            (Self::Source { .. } | Self::InputSet { .. }, None) => {}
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
    #[error("invalid input set revision")]
    InputSet,
}
