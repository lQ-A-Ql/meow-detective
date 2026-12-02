use std::sync::atomic::AtomicBool;

use serde::{Deserialize, Serialize};

use super::super::{
    collection_content::CollectionContent, collection_frozen::FrozenCollectionSource,
    collection_memory,
};
use super::{CollectionPlanError, ImageCollectionPlan};
use crate::{
    datasource_service::{ImageFilesystemCandidate, ImageFilesystemProbe, LvmDiscoverySource},
    source_runtime::snapshot::SourceSnapshot,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ImageCollectionCatalogSnapshot {
    pub sources: Vec<LvmDiscoverySource>,
    pub probes: Vec<ImageFilesystemProbe>,
    pub content_manifests: Vec<String>,
    snapshot: SourceSnapshot,
    source_snapshots: Vec<SourceSnapshot>,
    content_fingerprint: String,
    md_members: Vec<crate::mdraid::MdRaidMemberPlan>,
    observations: Vec<Vec<domain::structure::NativeObservation>>,
    logical_volumes: Vec<ImageFilesystemCandidate>,
    btrfs_pools: Vec<crate::btrfs_pool::BtrfsPoolPlan>,
}

impl ImageCollectionPlan {
    pub fn catalog_snapshot(&self) -> Result<ImageCollectionCatalogSnapshot, CollectionPlanError> {
        self.validate_snapshot()?;
        let manifests = self
            .sources
            .iter()
            .map(|source| {
                let content = self.source_input(&source.source_path, &source.source_kind)?;
                content.identity_sha256().map_err(CollectionPlanError::from)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(ImageCollectionCatalogSnapshot {
            sources: self.sources.clone(),
            probes: self.probes.clone(),
            content_manifests: manifests,
            snapshot: self.snapshot.clone(),
            source_snapshots: self.source_snapshots.clone(),
            content_fingerprint: self.content.fingerprint(),
            md_members: self.md_members.clone(),
            observations: self.observations.clone(),
            logical_volumes: self.logical_volumes.clone(),
            btrfs_pools: self.btrfs_pools.clone(),
        })
    }

    pub fn restore_catalog_snapshot(
        snapshot: ImageCollectionCatalogSnapshot,
        inputs: Vec<FrozenCollectionSource>,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        super::check_cancel(cancel)?;
        snapshot.snapshot.validate()?;
        if snapshot.sources.len() != inputs.len()
            || snapshot.probes.len() != inputs.len()
            || snapshot.content_manifests.len() != inputs.len()
            || snapshot.source_snapshots.len() != inputs.len()
            || snapshot.observations.len() != inputs.len()
        {
            return Err(CollectionPlanError::MemberMismatch);
        }
        for (index, input) in inputs.iter().enumerate() {
            let manifest = input.identity_sha256()?;
            if input.source() != &snapshot.sources[index]
                || manifest != snapshot.content_manifests[index]
            {
                return Err(CollectionPlanError::MemberMismatch);
            }
            snapshot.source_snapshots[index].validate()?;
        }
        let content = CollectionContent::from_frozen(inputs)?;
        if content.fingerprint() != snapshot.content_fingerprint {
            return Err(CollectionPlanError::MemberMismatch);
        }
        let reservation = source_kernel::resource_budget::global_pool()
            .acquire(
                source_kernel::resource_budget::Resources {
                    bytes: collection_memory::PREPARATION_BYTES,
                    metadata: collection_memory::RETAINED_BYTES,
                    catalogs: 1,
                    ..Default::default()
                },
                Some(cancel),
            )
            .map_err(source_kernel::resource_budget::ResourceError::into_io)?;
        let memory = collection_memory::retain(
            reservation,
            &snapshot.sources,
            &snapshot.probes,
            &snapshot.snapshot,
            &snapshot.md_members,
            &snapshot.observations,
            &snapshot.logical_volumes,
            &snapshot.btrfs_pools,
        )?;
        let plan = Self {
            sources: snapshot.sources,
            probes: snapshot.probes,
            snapshot: snapshot.snapshot,
            source_snapshots: snapshot.source_snapshots,
            content,
            md_members: snapshot.md_members,
            observations: snapshot.observations,
            logical_volumes: snapshot.logical_volumes,
            btrfs_pools: snapshot.btrfs_pools,
            _memory: memory,
        };
        plan.validate_snapshot()?;
        Ok(plan)
    }
}
