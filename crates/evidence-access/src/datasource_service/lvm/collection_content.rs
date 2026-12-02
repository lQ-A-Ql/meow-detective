use super::collection::CollectionPlanError;
use crate::{
    datasource_service::LvmDiscoverySource,
    source_runtime::{
        self,
        collection_input::CollectionInput,
        content::{self, SourceContent},
    },
};
use source_kernel::resource_budget::{current_pool, global_pool, ResourcePermit, Resources};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

pub(super) struct CollectionContent {
    identities: Vec<Arc<CollectionInput>>,
    factories: Vec<evidence_core::SharedReaderFactory>,
    _permits: Arc<Vec<Arc<ResourcePermit>>>,
    failed_reads: Arc<AtomicBool>,
}

impl std::fmt::Debug for CollectionContent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(&self.identities).finish()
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
            failed_reads: Arc::new(AtomicBool::new(false)),
        })
    }

    pub(super) fn fingerprint(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        let physical = self
            .identities
            .iter()
            .all(|identity| matches!(identity.as_ref(), CollectionInput::PhysicalManifest(_)));
        if physical {
            digest.update(b"collection-logical-content-v1");
        } else {
            digest.update(b"collection-input-identities-v2");
        }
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
                digest.update(content.logical_sha256.as_bytes());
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
        let mut permits = Vec::new();
        let mut factories = Vec::new();
        let mut total_bytes = 0u64;
        for source in sources {
            super::collection::check_cancel(cancel)?;
            let pool = current_pool();
            let used = pool.snapshot().0;
            let limits = pool.limits();
            let (parse_bytes, parse_metadata) = if source.source_kind == domain::DataSourceKind::E01
            {
                (1024 * 1024 * 1024, 258 * 1024 * 1024)
            } else {
                let parse = source_kernel::source_runtime::resources::raw_parse_request();
                (parse.bytes, parse.metadata)
            };
            if parse_bytes <= limits.bytes
                && parse_metadata <= limits.metadata
                && (used.bytes > limits.bytes - parse_bytes
                    || used.metadata > limits.metadata - parse_metadata)
            {
                return Err(source_kernel::resource_budget::ResourceError::Busy
                    .into_io()
                    .into());
            }
            let factory = source_runtime::open_factory_with_cancel(
                &source.source_path,
                &source.source_kind,
                cancel,
            )?;
            let bytes = SourceContent::estimated_bytes(factory.logical_size())?;
            total_bytes = total_bytes
                .checked_add(bytes)
                .ok_or(content::ContentError::InvalidIdentity)?;
            let limit = 128 * 1024 * 1024;
            if total_bytes > limit {
                return Err(source_kernel::resource_budget::ResourceError::Limit {
                    resource: domain::structure::ResourceKind::Bytes,
                    required: total_bytes,
                    limit,
                }
                .into_io()
                .into());
            }
            let permit = global_pool()
                .acquire(
                    Resources {
                        bytes,
                        metadata: bytes,
                        ..Default::default()
                    },
                    Some(cancel),
                )
                .map_err(source_kernel::resource_budget::ResourceError::into_io)?;
            permits.push(Arc::new(permit));
            factories.push(factory);
        }
        let identities = capture_source_batches(sources, &factories, cancel)?;
        Ok(Self {
            identities,
            factories,
            _permits: Arc::new(permits),
            failed_reads: Arc::new(AtomicBool::new(false)),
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
            CollectionInput::PhysicalManifest(content) => Ok(content::VerifiedFactory::wrap(
                inner,
                Arc::new(content.clone()),
                self._permits.clone(),
                self.failed_reads.clone(),
            )),
            CollectionInput::MappedVersion(_) => Ok(inner),
        }
    }

    pub(super) fn validate_reads(&self) -> Result<(), CollectionPlanError> {
        if self.failed_reads.load(std::sync::atomic::Ordering::Acquire) {
            return Err(content::ContentError::Changed.into());
        }
        Ok(())
    }

    pub(super) fn verify(&self, cancel: &AtomicBool) -> Result<(), CollectionPlanError> {
        let total_lanes = collection_scan_lanes(content::worker_limit()?);
        let batch_width = (total_lanes / 4).max(1);
        for start in (0..self.identities.len()).step_by(batch_width) {
            super::collection::check_cancel(cancel)?;
            let end = (start + batch_width).min(self.identities.len());
            let workers = total_lanes / (end - start);
            std::thread::scope(|scope| -> Result<(), CollectionPlanError> {
                let handles = self.identities[start..end]
                    .iter()
                    .zip(&self.factories[start..end])
                    .map(|(identity, factory)| {
                        let pool = source_kernel::resource_budget::current_pool();
                        scope.spawn(move || {
                            let _resources = pool.enter();
                            identity.verify_factory_with_workers(factory, cancel, workers)
                        })
                    })
                    .collect::<Vec<_>>();
                for handle in handles {
                    handle
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))?;
                }
                Ok(())
            })?;
        }
        Ok(())
    }
}

fn capture_source_batches(
    sources: &[LvmDiscoverySource],
    factories: &[evidence_core::SharedReaderFactory],
    cancel: &AtomicBool,
) -> Result<Vec<Arc<CollectionInput>>, CollectionPlanError> {
    let total_lanes = collection_scan_lanes(content::worker_limit()?);
    let batch_width = (total_lanes / 4).max(1);
    let mut identities = Vec::with_capacity(factories.len());
    for start in (0..factories.len()).step_by(batch_width) {
        super::collection::check_cancel(cancel)?;
        let end = (start + batch_width).min(factories.len());
        let workers = total_lanes / (end - start);
        let scanned = std::thread::scope(|scope| {
            let handles = sources[start..end]
                .iter()
                .zip(&factories[start..end])
                .map(|(source, factory)| {
                    let pool = source_kernel::resource_budget::current_pool();
                    scope.spawn(move || {
                        let _resources = pool.enter();
                        content::capture_factory_with_workers(
                            &source.source_path,
                            &source.source_kind,
                            factory,
                            cancel,
                            workers,
                        )
                    })
                })
                .collect::<Vec<_>>();
            handles
                .into_iter()
                .map(|handle| {
                    handle
                        .join()
                        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
                })
                .collect::<Vec<_>>()
        });
        for identity in scanned {
            identities.push(Arc::new(identity?.into()));
        }
    }
    Ok(identities)
}

fn collection_scan_lanes(cpu_workers: usize) -> usize {
    cpu_workers
        .saturating_mul(2)
        .min(global_pool().limits().readers as usize)
        .max(4)
}
