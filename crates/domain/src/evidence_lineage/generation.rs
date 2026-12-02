use serde::{Deserialize, Serialize};

use crate::structure::SourceRevisionRef;

use super::{validation, EvidenceLineageError};

/// An already assigned immutable generation, independent of execution ownership.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "GenerationRecord")]
pub struct GenerationRef {
    source_revision: SourceRevisionRef,
    generation: String,
}

impl GenerationRef {
    pub fn new(
        source_revision: SourceRevisionRef,
        generation: impl Into<String>,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            source_revision,
            generation: generation.into(),
        };
        value.validate()?;
        Ok(value)
    }

    pub fn source_revision(&self) -> &SourceRevisionRef {
        &self.source_revision
    }

    pub fn generation(&self) -> &str {
        &self.generation
    }

    pub fn case_id(&self) -> &str {
        &self.source_revision.case_id
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        validation::revision(&self.source_revision)?;
        validation::text(&self.generation, "generation")
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GenerationRecord {
    #[serde(deserialize_with = "validation::deserialize_revision")]
    source_revision: SourceRevisionRef,
    generation: String,
}

impl TryFrom<GenerationRecord> for GenerationRef {
    type Error = EvidenceLineageError;

    fn try_from(value: GenerationRecord) -> Result<Self, Self::Error> {
        Self::new(value.source_revision, value.generation)
    }
}
