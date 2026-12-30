use serde::{Deserialize, Deserializer, Serialize};

use super::{
    digest, validate_binding, StructureBootstrapDefinition, StructureBootstrapError,
    StructureBootstrapSourceKind,
};
use crate::structure::{canonical_identity_digest, SourceCaptureRef, SourceRevisionContent};

/// Native observation evidence, without a whole-source byte verification claim.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureBootstrapObservationReceipt {
    pub id: String,
    pub definition: StructureBootstrapDefinition,
    pub capture: SourceCaptureRef,
    pub owner_id: String,
    pub content: SourceRevisionContent,
}

impl StructureBootstrapObservationReceipt {
    pub fn new(
        definition: StructureBootstrapDefinition,
        capture: SourceCaptureRef,
        owner_id: String,
        content: SourceRevisionContent,
    ) -> Result<Self, StructureBootstrapError> {
        let mut value = Self {
            id: String::new(),
            definition,
            capture,
            owner_id,
            content,
        };
        value.validate_content()?;
        value.id = value.canonical_id()?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<(), StructureBootstrapError> {
        self.validate_content()?;
        if self.id != self.canonical_id()? {
            return Err(StructureBootstrapError::IdentityMismatch);
        }
        Ok(())
    }

    pub fn canonical_id(&self) -> Result<String, StructureBootstrapError> {
        Ok(canonical_identity_digest(
            "structure-bootstrap-observation-receipt-v1",
            &(
                &self.definition,
                &self.capture,
                &self.owner_id,
                &self.content,
            ),
        )?)
    }

    fn validate_content(&self) -> Result<(), StructureBootstrapError> {
        validate_binding(&self.definition, &self.capture, &self.owner_id)?;
        if self.content.acquisition_id != self.capture.acquisition_id
            || self.content
                != SourceRevisionContent::observed(
                    self.capture.acquisition_id.clone(),
                    self.content.logical_size,
                    self.content.metadata_identity.clone(),
                )
        {
            return Err(StructureBootstrapError::Observation);
        }
        self.content
            .validate()
            .map_err(|_| StructureBootstrapError::Observation)?;
        let metadata = self.content.metadata_identity.as_deref();
        let expected = match self.definition.source_kind {
            StructureBootstrapSourceKind::LocalDisk => {
                if metadata.is_some() || self.content.logical_size == 0 {
                    return Err(StructureBootstrapError::Observation);
                }
                return Ok(());
            }
            StructureBootstrapSourceKind::LogicalDirectory
            | StructureBootstrapSourceKind::LogicalArchive => {
                metadata.and_then(|value| value.strip_prefix("source-catalog:"))
            }
            StructureBootstrapSourceKind::RawFile
            | StructureBootstrapSourceKind::E01File
            | StructureBootstrapSourceKind::FlatVmdk
            | StructureBootstrapSourceKind::VirtualDiskFile => {
                metadata.and_then(|value| value.strip_prefix("metadata-blake3-v3:"))
            }
            StructureBootstrapSourceKind::AndroidSparse if self.content.logical_size > 0 => {
                metadata.and_then(|value| value.strip_prefix("metadata-blake3-v3:"))
            }
            StructureBootstrapSourceKind::NestedRange if self.content.logical_size > 0 => metadata,
            _ => None,
        };
        digest(expected.ok_or(StructureBootstrapError::Observation)?)
            .map_err(|_| StructureBootstrapError::Observation)
    }
}

impl<'de> Deserialize<'de> for StructureBootstrapObservationReceipt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureBootstrapObservationReceipt",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            id: String,
            definition: StructureBootstrapDefinition,
            capture: SourceCaptureRef,
            owner_id: String,
            content: SourceRevisionContent,
        }
        let value = Record::deserialize(deserializer)?;
        value.validate().map_err(serde::de::Error::custom)?;
        Ok(value)
    }
}
