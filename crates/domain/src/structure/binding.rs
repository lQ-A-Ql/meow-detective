use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use super::{SourceCaptureRef, SourceRevisionRef, ViewModelError};

/// Immutable snapshot of a server-side read scope.
///
/// The scope owns the live leases and validation; this value is the portable
/// identity a transport may carry. Clients echo it as an expectation and never
/// construct an authoritative one.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SourceBinding {
    pub capture: SourceCaptureRef,
    pub scope_fingerprint: String,
    pub generation_identity: String,
    pub dependencies: Vec<SourceRevisionRef>,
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
        let value = Self {
            capture,
            scope_fingerprint: scope_fingerprint.into(),
            generation_identity: generation_identity.into(),
            dependencies,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<(), ViewModelError> {
        self.capture.validate()?;
        if !is_sha256_hex(&self.scope_fingerprint) {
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
        let mut seen = BTreeSet::new();
        for dependency in &self.dependencies {
            if dependency.case_id != self.capture.source.case_id {
                return Err(ViewModelError::EmptyField {
                    field: "dependencies.case_id",
                });
            }
            if !seen.insert(dependency.source_id.as_str()) {
                return Err(ViewModelError::EmptyField {
                    field: "dependencies",
                });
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

fn revision_key(revision: &SourceRevisionRef) -> (&str, &str, u64) {
    (&revision.case_id, &revision.source_id, revision.revision)
}

fn is_sha256_hex(value: &str) -> bool {
    value.len() == 64
        && value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}
