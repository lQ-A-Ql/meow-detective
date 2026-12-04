//! Runtime evidence for a generation published from a verified unlocked volume.

use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::{CapabilityKind, SourceCaptureRef, TargetSelector};
use import_core::bitlocker_catalog_service::{
    validate_bitlocker_catalog, BitLockerCatalogError, BitLockerCatalogResult,
    BitLockerCatalogSelection,
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::{frontier::CapabilityEntry, ActivityDefinition, RuntimeError};

pub const UNLOCKED_CATALOG_ADAPTER: &str = "bitlocker-catalog";
pub const UNLOCKED_CATALOG_VERSION: &str = "bitlocker-catalog/1";
pub const UNLOCKED_CATALOG_OPERATION: &str = "publish-unlocked-partition";
pub const UNLOCKED_CATALOG_ROLE: &str = "bitlocker-unlocked-partition";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnlockedCatalogParameters {
    pub selection: BitLockerCatalogSelection,
    pub input: super::native_discovery::NativeInputBinding,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UnlockedCatalogResult {
    pub catalog: BitLockerCatalogResult,
    pub input: super::native_discovery::NativeInputBinding,
}

impl UnlockedCatalogResult {
    pub fn source_capture(&self) -> &SourceCaptureRef {
        &self.catalog.identity.capture
    }

    pub fn source_complete(&self) -> bool {
        self.catalog.counts.failed == 0 && self.catalog.counts.incomplete_diagnostics == 0
    }

    pub fn namespace_target(&self) -> Result<TargetSelector, RuntimeError> {
        super::native_catalog::published_namespace_target(
            self.source_capture(),
            &self.catalog.namespace,
        )
    }

    pub fn capability(
        &self,
        scope_id: &str,
        proof: &SnapshotAnalysisProof,
    ) -> Result<CapabilityEntry, RuntimeError> {
        let platform = domain::DataSourcePlatform::from_storage_str(Some(&self.catalog.platform))
            .map_err(|_| RuntimeError::InvalidOutput)?;
        super::native_catalog::namespace_seed(
            self.source_capture(),
            &self.namespace_target()?,
            &self.catalog.namespace,
            &self.catalog.namespace_manifest.immutable_data_digest,
            platform,
            scope_id,
            proof,
        )
    }

    pub fn validate_binding(
        &self,
        activity: &ActivityDefinition,
        capabilities: &[CapabilityEntry],
        proof: &SnapshotAnalysisProof,
    ) -> Result<(), RuntimeError> {
        let parameters: UnlockedCatalogParameters =
            serde_json::from_value(activity.parameters.clone())
                .map_err(|_| RuntimeError::InvalidDefinition)?;
        if parameters.selection != self.catalog.identity.selection()
            || parameters.input != self.input
            || activity.subject.source() != Some(self.source_capture())
            || activity.work.adapter_id != UNLOCKED_CATALOG_ADAPTER
            || parameters.input.capture != *self.source_capture()
            || parameters.input.capability.revision != self.source_capture().source.revision
            || activity.work.input_capability_versions
                != std::collections::BTreeSet::from([parameters.input.capability.id])
            || capabilities != [self.capability(&activity.scope_id, proof)?]
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub fn validate_stored(
        &self,
        connection: &rusqlite::Connection,
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        validate_bitlocker_catalog(&self.catalog, connection, root, cancel).map_err(catalog_error)
    }
}

pub fn catalog_error(error: BitLockerCatalogError) -> RuntimeError {
    use domain::structure::{ConflictReason, TargetFailure};
    match error {
        BitLockerCatalogError::LostOwner => RuntimeError::LostOwner,
        BitLockerCatalogError::Database(persistence_sqlite::DbError::SourceRevisionChanged) => {
            RuntimeError::Target(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
        }
        BitLockerCatalogError::Database(error) => {
            super::native_catalog::catalog_database_error(error)
        }
        BitLockerCatalogError::Enumeration(import_core::parallel_enum::ParallelEnumError::Io(
            error,
        )) => super::proof_state::classify(error),
        BitLockerCatalogError::Enumeration(
            import_core::parallel_enum::ParallelEnumError::Staging(error),
        ) => super::native_catalog::catalog_database_error(error),
        BitLockerCatalogError::Io(error) => super::proof_state::classify(error),
        BitLockerCatalogError::Publication | BitLockerCatalogError::Encoding(_) => {
            RuntimeError::InvalidOutput
        }
        BitLockerCatalogError::PartitionRoot => {
            RuntimeError::Target(TargetFailure::CorruptMetadata {
                reason: domain::structure::MetadataFailure::InconsistentReferences,
            })
        }
        BitLockerCatalogError::Identity | BitLockerCatalogError::GenerationChanged => {
            RuntimeError::Target(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
        }
        BitLockerCatalogError::UnsupportedFilesystem => {
            RuntimeError::Target(TargetFailure::UnsupportedFeature {
                capability: CapabilityKind::Namespace,
            })
        }
        BitLockerCatalogError::DecryptionMaterial => {
            RuntimeError::Target(TargetFailure::MissingEvidence {
                requirement: domain::structure::EvidenceRequirement::DecryptionMaterial,
            })
        }
        BitLockerCatalogError::Cancelled => RuntimeError::Target(TargetFailure::Cancelled {
            scope: domain::structure::CancellationScope::Run,
        }),
        error => super::proof_state::classify(std::io::Error::other(error)),
    }
}
