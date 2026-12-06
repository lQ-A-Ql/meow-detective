use serde::{Deserialize, Serialize};

use super::{view::valid_sha256, SourceCaptureRef, SourceRevisionRef, ViewModelError};

/// Immutable snapshot of a server-side read scope.
///
/// The scope owns the live leases and validation; this value is the portable
/// identity a transport may carry. Clients echo it as an expectation and never
/// construct an authoritative one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "BindingRecord")]
pub struct SourceBinding {
    capture: SourceCaptureRef,
    scope_fingerprint: String,
    generation_identity: String,
    dependencies: Vec<SourceRevisionRef>,
}

impl SourceBinding {
    pub fn new(
        capture: SourceCaptureRef,
        scope_fingerprint: impl Into<String>,
        generation_identity: impl Into<String>,
        mut dependencies: Vec<SourceRevisionRef>,
    ) -> Result<Self, ViewModelError> {
        dependencies.sort_by(|left, right| revision_key(left).cmp(&revision_key(right)));
        dependencies.dedup();
        Self::from_canonical(
            capture,
            scope_fingerprint,
            generation_identity,
            dependencies,
        )
    }

    pub fn from_canonical(
        capture: SourceCaptureRef,
        scope_fingerprint: impl Into<String>,
        generation_identity: impl Into<String>,
        dependencies: Vec<SourceRevisionRef>,
    ) -> Result<Self, ViewModelError> {
        let value = Self {
            capture,
            scope_fingerprint: scope_fingerprint.into(),
            generation_identity: generation_identity.into(),
            dependencies,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn capture(&self) -> &SourceCaptureRef {
        &self.capture
    }

    pub fn scope_fingerprint(&self) -> &str {
        &self.scope_fingerprint
    }

    pub fn generation_identity(&self) -> &str {
        &self.generation_identity
    }

    pub fn dependencies(&self) -> &[SourceRevisionRef] {
        &self.dependencies
    }

    pub fn validate(&self) -> Result<(), ViewModelError> {
        self.capture.validate()?;
        if !valid_sha256(&self.scope_fingerprint) {
            return Err(ViewModelError::InvalidDigest {
                field: "scope_fingerprint",
            });
        }
        if self.generation_identity.trim().is_empty() {
            return Err(ViewModelError::EmptyField {
                field: "generation_identity",
            });
        }
        if self.dependencies.is_empty() {
            return Err(ViewModelError::EmptyField {
                field: "dependencies",
            });
        }
        for dependency in &self.dependencies {
            if dependency.case_id != self.capture.source.case_id {
                return Err(ViewModelError::CrossCaseParents);
            }
            if dependency.source_id.trim().is_empty() {
                return Err(ViewModelError::EmptyField {
                    field: "dependencies.source_id",
                });
            }
            if dependency.revision == 0 {
                return Err(ViewModelError::UnregisteredRevision);
            }
        }
        for pair in self.dependencies.windows(2) {
            if revision_key(&pair[0]) >= revision_key(&pair[1])
                || pair[0].source_id == pair[1].source_id
            {
                return Err(ViewModelError::NonCanonicalParents);
            }
        }
        if !self.dependencies.contains(&self.capture.source) {
            return Err(ViewModelError::EmptyField {
                field: "dependencies",
            });
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct BindingRecord {
    capture: SourceCaptureRef,
    scope_fingerprint: String,
    generation_identity: String,
    dependencies: Vec<SourceRevisionRef>,
}

impl TryFrom<BindingRecord> for SourceBinding {
    type Error = ViewModelError;

    fn try_from(value: BindingRecord) -> Result<Self, Self::Error> {
        Self::from_canonical(
            value.capture,
            value.scope_fingerprint,
            value.generation_identity,
            value.dependencies,
        )
    }
}

fn revision_key(revision: &SourceRevisionRef) -> (&str, &str, u64) {
    (&revision.case_id, &revision.source_id, revision.revision)
}
