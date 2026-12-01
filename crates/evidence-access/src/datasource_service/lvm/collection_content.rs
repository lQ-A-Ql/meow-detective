use super::collection::CollectionPlanError;
use crate::{
    datasource_service::LvmDiscoverySource,
    source_runtime::{
        self,
        content::{self, SourceContent},
    },
};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) struct CollectionContent {
    identities: Vec<Arc<SourceContent>>,
    factories: Vec<evidence_core::SharedReaderFactory>,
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
    pub(super) fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut identities = self.identities.iter().collect::<Vec<_>>();
        identities.sort_by(|left, right| left.source_path.cmp(&right.source_path));
        let payload = serde_json::to_vec(&identities).expect("source metadata serializes");
        hex::encode(Sha256::digest(&payload))
    }

    pub(super) fn capture(
        sources: &[LvmDiscoverySource],
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let mut identities = Vec::with_capacity(sources.len());
        let mut factories = Vec::with_capacity(sources.len());
        for source in sources {
            super::collection::check_cancel(cancel)?;
            let factory = source_runtime::open_factory_with_cancel(
                &source.source_path,
                &source.source_kind,
                cancel,
            )?;
            identities.push(Arc::new(content::capture_factory(
                &source.source_path,
                &source.source_kind,
                &factory,
                cancel,
            )?));
            factories.push(factory);
        }
        Ok(Self {
            identities,
            factories,
        })
    }

    pub(super) fn get(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<&Arc<SourceContent>, CollectionPlanError> {
        let canonical = path.canonicalize()?.to_string_lossy().into_owned();
        self.identities
            .iter()
            .find(|identity| identity.source_path == canonical && identity.source_kind == *kind)
            .ok_or(CollectionPlanError::MemberMismatch)
    }

    pub(super) fn factory(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
        cancel: &AtomicBool,
    ) -> Result<evidence_core::SharedReaderFactory, CollectionPlanError> {
        let identity = self.get(path, kind)?;
        identity.validate_snapshot(cancel)?;
        let index = self
            .identities
            .iter()
            .position(|known| std::ptr::eq(known, identity))
            .ok_or(CollectionPlanError::MemberMismatch)?;
        self.factories[index].validate_snapshot()?;
        Ok(content::SnapshotFactory::wrap(
            self.factories[index].clone(),
            identity.clone(),
        ))
    }
}
