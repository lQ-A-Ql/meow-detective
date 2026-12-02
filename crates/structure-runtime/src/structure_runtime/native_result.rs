use std::{path::Path, sync::atomic::AtomicBool};

use domain::structure::SourceCaptureRef;
use import_core::native_catalog_service::CatalogBuildResult;
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::{
    frontier::CapabilityEntry,
    native_discovery::{DerivedPublicationResult, NativeObservationResult},
    ActivityDefinition, RuntimeError,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "result",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum NativeActivityResult {
    Catalog(CatalogBuildResult),
    PublishedCatalog(super::native_catalog::PublishedCatalogResult),
    Observation(NativeObservationResult),
    Derived(DerivedPublicationResult),
    Ceph(super::native_ceph::NativeCephResult),
    Namespace(super::native_catalog::NativeNamespaceResult),
    UnlockedCatalog(Box<super::native_unlocked_catalog::UnlockedCatalogResult>),
}

impl NativeActivityResult {
    pub(super) fn payload(&self) -> Result<serde_json::Value, RuntimeError> {
        let value = match self {
            Self::Catalog(result) => serde_json::to_value(result),
            Self::PublishedCatalog(result) => serde_json::to_value(result),
            Self::Observation(result) => serde_json::to_value(result),
            Self::Derived(result) => serde_json::to_value(result),
            Self::Ceph(result) => serde_json::to_value(result),
            Self::Namespace(result) => serde_json::to_value(result),
            Self::UnlockedCatalog(result) => serde_json::to_value(result),
        };
        value.map_err(|_| RuntimeError::InvalidOutput)
    }

    pub(super) fn kind(&self) -> &'static str {
        match self {
            Self::Catalog(_) => "catalog",
            Self::PublishedCatalog(_) => "published_catalog",
            Self::Observation(_) => "observation",
            Self::Derived(_) => "derived",
            Self::Ceph(_) => "ceph",
            Self::Namespace(_) => "namespace",
            Self::UnlockedCatalog(_) => "unlocked_catalog",
        }
    }
    pub fn source_capture(&self) -> &SourceCaptureRef {
        match self {
            Self::Catalog(result) => &result.capture,
            Self::PublishedCatalog(result) => &result.capture,
            Self::Observation(result) => result.capture(),
            Self::Derived(result) => result.capture(),
            Self::Ceph(result) => result.source_capture(),
            Self::Namespace(result) => &result.capture,
            Self::UnlockedCatalog(result) => result.source_capture(),
        }
    }

    pub fn source_complete(&self) -> Option<bool> {
        match self {
            Self::Catalog(result) => {
                Some(result.counts.failed == 0 && result.counts.incomplete_diagnostics == 0)
            }
            Self::Derived(_) => Some(true),
            Self::Ceph(result) => result.source_complete(),
            Self::UnlockedCatalog(result) => Some(result.source_complete()),
            Self::PublishedCatalog(_) | Self::Observation(_) | Self::Namespace(_) => None,
        }
    }

    pub fn requires_registered_scope(&self) -> bool {
        match self {
            Self::Observation(_) | Self::Derived(_) => true,
            Self::Ceph(result) => result.is_derived(),
            Self::Catalog(_)
            | Self::PublishedCatalog(_)
            | Self::Namespace(_)
            | Self::UnlockedCatalog(_) => false,
        }
    }

    pub fn is_derived_source(&self) -> bool {
        match self {
            Self::Derived(_) => true,
            Self::Ceph(result) => result.is_derived(),
            Self::Catalog(_)
            | Self::PublishedCatalog(_)
            | Self::Observation(_)
            | Self::UnlockedCatalog(_)
            | Self::Namespace(_) => false,
        }
    }

    pub(super) fn validate_binding(
        &self,
        activity: &ActivityDefinition,
        capabilities: &[CapabilityEntry],
        target_results: &[domain::structure::TargetResult],
        proof: &SnapshotAnalysisProof,
    ) -> Result<(), RuntimeError> {
        match self {
            Self::Catalog(result) => {
                if activity.subject.source() != Some(&result.capture) {
                    return Err(RuntimeError::InvalidOutput);
                }
                super::native_catalog::validate_capabilities(
                    result,
                    &activity.scope_id,
                    capabilities,
                    proof,
                )?;
            }
            Self::PublishedCatalog(result) => {
                result.validate_binding(activity, capabilities, proof)?;
            }
            Self::Observation(result) => {
                result.validate_binding(
                    &activity.subject,
                    &activity.work.input_capability_versions,
                    capabilities,
                )?;
            }
            Self::Derived(result) => {
                result.validate_binding(
                    &activity.subject,
                    &activity.work.input_capability_versions,
                    capabilities,
                )?;
                if result.parents.iter().any(|parent| {
                    !proof
                        .receipt()
                        .dependency_revisions
                        .contains(&parent.capture.source)
                }) {
                    return Err(RuntimeError::InvalidOutput);
                }
            }
            Self::Ceph(result) => {
                result.validate_binding(activity, capabilities, proof)?;
                if result.is_derived()
                    && result.inputs().iter().any(|input| {
                        !proof
                            .receipt()
                            .dependency_revisions
                            .contains(&input.capture.source)
                    })
                {
                    return Err(RuntimeError::InvalidOutput);
                }
            }
            Self::Namespace(result) => {
                result.validate_binding(activity, capabilities, target_results, proof)?;
            }
            Self::UnlockedCatalog(result) => {
                result.validate_binding(activity, capabilities, proof)?;
            }
        }
        let output =
            serde_json::to_vec(&self.payload()?).map_err(|_| RuntimeError::InvalidOutput)?;
        if proof.receipt().source_revision != self.source_capture().source
            || proof.receipt().output_sha256 != infrastructure::hashing::sha256_bytes(&output)
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub(super) fn validate_stored(
        &self,
        connection: &rusqlite::Connection,
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        match self {
            Self::Catalog(result) => {
                super::native_catalog::validate_result(result, connection, root, cancel)
            }
            Self::PublishedCatalog(result) => result.validate_stored(connection, root, cancel),
            Self::Observation(result) => result.validate_stored(connection, root, cancel),
            Self::Derived(result) => result.validate_stored(connection, root, cancel),
            Self::Ceph(result) => result.validate_stored(connection, root, cancel),
            Self::Namespace(result) => result.validate_stored(connection, root, cancel),
            Self::UnlockedCatalog(result) => result.validate_stored(connection, root, cancel),
        }
    }
}
