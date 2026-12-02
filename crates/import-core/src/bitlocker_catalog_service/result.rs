use domain::structure::{canonical_identity, SourceCaptureRef};
use persistence_source::fjall::{SourceGenerationManifest, VersionedEnvelope};
use serde::{Deserialize, Serialize};

use crate::native_catalog_service::{CatalogCounts, CatalogNamespaceLocator};

use super::BitLockerCatalogError;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BitLockerCatalogIdentity {
    pub capture: SourceCaptureRef,
    pub partition_index: u32,
    pub partition_offset: u64,
    pub partition_length: u64,
    pub metadata_fingerprint: String,
    pub filesystem: String,
}

impl BitLockerCatalogIdentity {
    pub fn selection(&self) -> super::BitLockerCatalogSelection {
        super::BitLockerCatalogSelection {
            capture: self.capture.clone(),
            partition_index: self.partition_index,
            metadata_fingerprint: self.metadata_fingerprint.clone(),
        }
    }

    pub fn request_hint(&self) -> Result<String, BitLockerCatalogError> {
        self.selection().request_hint()
    }

    pub fn validate(&self) -> Result<(), BitLockerCatalogError> {
        self.selection().validate()?;
        if self
            .partition_offset
            .checked_add(self.partition_length)
            .is_none()
        {
            return Err(BitLockerCatalogError::Identity);
        }
        if !matches!(self.filesystem.as_str(), "NTFS" | "FAT" | "EXFAT") {
            return Err(BitLockerCatalogError::UnsupportedFilesystem);
        }
        Ok(())
    }

    pub fn adapter_hint(&self) -> Result<String, BitLockerCatalogError> {
        self.validate()?;
        canonical_identity("bitlocker-catalog-v1", self)
            .map_err(|_| BitLockerCatalogError::Identity)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BitLockerCatalogPublication {
    pub generation: String,
    pub parent_generation: String,
    pub parent_manifest: SourceGenerationManifest,
    pub manifest: SourceGenerationManifest,
    pub batch_receipt: String,
    pub work_key: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BitLockerCatalogResult {
    pub identity: BitLockerCatalogIdentity,
    pub platform: String,
    pub counts: CatalogCounts,
    pub warnings: Vec<String>,
    pub publication: BitLockerCatalogPublication,
    pub namespace_manifest: SourceGenerationManifest,
    pub namespace: CatalogNamespaceLocator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CatalogRecord {
    pub identity: BitLockerCatalogIdentity,
    pub platform: String,
    pub counts: CatalogCounts,
    pub warnings: Vec<String>,
    pub parent_generation: String,
    pub parent_manifest: SourceGenerationManifest,
    pub generation: String,
    pub attempt_id: String,
    pub work_key: String,
}

impl CatalogRecord {
    pub fn from_result(result: &BitLockerCatalogResult) -> Self {
        Self {
            identity: result.identity.clone(),
            platform: result.platform.clone(),
            counts: result.counts.clone(),
            warnings: result.warnings.clone(),
            parent_generation: result.publication.parent_generation.clone(),
            parent_manifest: result.publication.parent_manifest.clone(),
            generation: result.publication.generation.clone(),
            attempt_id: result.publication.manifest.attempt_id.clone(),
            work_key: result.publication.work_key.clone(),
        }
    }

    pub fn envelope(&self) -> Result<VersionedEnvelope, BitLockerCatalogError> {
        Ok(VersionedEnvelope::new(
            "bitlocker_catalog_publication",
            1,
            self.identity.adapter_hint()?,
            &self.identity.capture.source.source_id,
            self.identity.capture.source.revision,
            serde_json::to_vec(self)?,
        ))
    }
}

pub(super) fn marker_key(
    identity: &BitLockerCatalogIdentity,
) -> Result<Vec<u8>, BitLockerCatalogError> {
    Ok(persistence_source::fjall::encode_key(
        "bitlocker-catalog",
        &[persistence_source::fjall::KeyPart::Text(
            identity.adapter_hint()?,
        )],
    )?)
}
