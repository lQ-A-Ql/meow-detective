use std::{path::Path, sync::atomic::AtomicBool};

use domain::{structure::SourceCaptureRef, DataSourceKind};
use import_core::native_catalog_service::CatalogNamespaceLocator;
use persistence_source::store::SourceGenerationManifest;
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::super::{
    frontier::CapabilityEntry, native_discovery::NativeCatalogPublication, ActivityDefinition,
    RuntimeError,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PublishedCatalogResult {
    pub capture: SourceCaptureRef,
    pub source_kind: DataSourceKind,
    pub platform: String,
    pub publication: PublishedCatalogPublication,
    pub manifest: SourceGenerationManifest,
    pub namespace: CatalogNamespaceLocator,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "publication",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum PublishedCatalogPublication {
    Imported(import_core::native_catalog_service::CatalogPublication),
    Derived(NativeCatalogPublication),
}

impl PublishedCatalogResult {
    pub fn namespace_target(&self) -> Result<domain::structure::TargetSelector, RuntimeError> {
        let mut target = super::published_namespace_target(&self.capture, &self.namespace)?;
        if matches!(self.publication, PublishedCatalogPublication::Imported(_)) {
            let domain::structure::TargetSelector::Namespace { view_id, .. } = &mut target else {
                return Err(RuntimeError::InvalidOutput);
            };
            *view_id =
                domain::structure::canonical_identity("registered-source-view-v1", &self.capture)?;
        }
        Ok(target)
    }

    pub fn validate_binding(
        &self,
        activity: &ActivityDefinition,
        capabilities: &[CapabilityEntry],
        proof: &SnapshotAnalysisProof,
    ) -> Result<(), RuntimeError> {
        if activity.subject.source() != Some(&self.capture)
            || capabilities != [self.capability(&activity.scope_id, proof)?]
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub fn validate_stored(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        if *self != super::published_query::query(connection, root, &self.capture, cancel)? {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub(in crate::structure_runtime) fn capability(
        &self,
        scope_id: &str,
        proof: &SnapshotAnalysisProof,
    ) -> Result<CapabilityEntry, RuntimeError> {
        let target = self.namespace_target()?;
        let platform = domain::DataSourcePlatform::from_storage_str(Some(&self.platform))
            .map_err(|_| RuntimeError::InvalidOutput)?;
        super::namespace_seed(
            &self.capture,
            &target,
            &self.namespace,
            &self.manifest.immutable_data_digest,
            platform,
            scope_id,
            proof,
        )
    }
}
