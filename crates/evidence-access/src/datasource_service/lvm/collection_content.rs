use super::collection::CollectionPlanError;
use crate::{
    datasource_service::LvmDiscoverySource,
    source_runtime::{
        self,
        collection_input::CollectionInput,
        content::{self, SourceContent},
    },
};
use source_kernel::resources::global_pool;
use source_kernel::resources::ResourcePermit;
use source_kernel::resources::Resources;
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) struct CollectionContent {
    identities: Vec<Arc<CollectionInput>>,
    factories: Vec<evidence_core::SharedReaderFactory>,
    _permits: Arc<Vec<Arc<ResourcePermit>>>,
}

impl std::fmt::Debug for CollectionContent {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_list().entries(&self.identities).finish()
    }
}

impl PartialEq for CollectionContent {
    fn eq(&self, other: &Self) -> bool {
        self.identities == other.identities
    }
}

impl Eq for CollectionContent {}

impl CollectionContent {
    pub(super) fn from_frozen(
        inputs: Vec<super::collection_frozen::FrozenCollectionSource>,
    ) -> Result<Self, CollectionPlanError> {
        let mut identities = Vec::with_capacity(inputs.len());
        let mut factories = Vec::with_capacity(inputs.len());
        let mut permits = Vec::with_capacity(inputs.len());
        for input in inputs {
            input.content.validate()?;
            input.factory.validate_snapshot()?;
            identities.push(Arc::new(input.content));
            factories.push(input.factory);
            permits.push(input.permit);
        }
        Ok(Self {
            identities,
            factories,
            _permits: Arc::new(permits),
        })
    }

    pub(super) fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};

        let physical = self
            .identities
            .iter()
            .all(|identity| matches!(identity.as_ref(), CollectionInput::PhysicalManifest(_)));
        let mut digest = Sha256::new();
        digest.update(if physical {
            &b"collection-logical-content-v1"[..]
        } else {
            &b"collection-input-identities-v2"[..]
        });
        let mut identities = self.identities.iter().collect::<Vec<_>>();
        identities.sort_by(|left, right| left.source_path().cmp(right.source_path()));
        for identity in identities {
            if physical {
                let content = identity
                    .physical_manifest()
                    .expect("physical collection input");
                digest.update((content.source_path.len() as u64).to_le_bytes());
                digest.update(content.source_path.as_bytes());
                digest.update(content.source_kind.to_string().as_bytes());
                digest.update(content.logical_size.to_le_bytes());
                digest.update(content.metadata_identity().as_bytes());
            } else {
                digest.update(
                    identity
                        .identity_sha256()
                        .expect("validated collection input")
                        .as_bytes(),
                );
            }
        }
        hex::encode(digest.finalize())
    }

    pub(super) fn capture(
        sources: &[LvmDiscoverySource],
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let mut identities = Vec::with_capacity(sources.len());
        let mut factories = Vec::with_capacity(sources.len());
        let mut permits = Vec::with_capacity(sources.len());
        for source in sources {
            super::collection::check_cancel(cancel)?;
            let bytes = SourceContent::estimated_bytes();
            let permit = global_pool()
                .try_acquire(
                    Resources {
                        bytes,
                        metadata: bytes,
                        ..Default::default()
                    },
                    Some(cancel),
                )
                .map_err(source_kernel::resources::ResourceError::into_io)?;
            let factory = source_runtime::open_factory_with_cancel(
                &source.source_path,
                &source.source_kind,
                cancel,
            )?;
            let identity = content::capture_factory(
                &source.source_path,
                &source.source_kind,
                &factory,
                cancel,
            )?;
            identities.push(Arc::new(identity.into()));
            factories.push(factory);
            permits.push(Arc::new(permit));
        }
        Ok(Self {
            identities,
            factories,
            _permits: Arc::new(permits),
        })
    }

    pub(super) fn get(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<&Arc<CollectionInput>, CollectionPlanError> {
        let canonical = path.canonicalize()?.to_string_lossy().into_owned();
        self.identities
            .iter()
            .find(|identity| identity.source_path() == canonical && identity.source_kind() == kind)
            .ok_or(CollectionPlanError::MemberMismatch)
    }

    pub(super) fn factory(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
        cancel: &AtomicBool,
        lvm: bool,
    ) -> Result<evidence_core::SharedReaderFactory, CollectionPlanError> {
        let identity = self.get(path, kind)?;
        super::collection::check_cancel(cancel)?;
        let index = self
            .identities
            .iter()
            .position(|known| std::ptr::eq(known, identity))
            .ok_or(CollectionPlanError::MemberMismatch)?;
        let inner = self.factories[index].clone();
        match identity.as_ref() {
            CollectionInput::PhysicalManifest(content) if lvm => Ok(
                content::SnapshotFactory::for_lvm(inner, Arc::new(content.clone())),
            ),
            CollectionInput::PhysicalManifest(content) => Ok(content::SnapshotFactory::wrap(
                inner,
                Arc::new(content.clone()),
            )),
            CollectionInput::MappedVersion(_) => Ok(inner),
        }
    }
}
