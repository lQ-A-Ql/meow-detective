use std::{
    collections::HashSet,
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::SourceCaptureRef;
use evidence_core::SharedReaderFactory;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use super::{
    collection::{self, CollectionPlanError, ImageCollectionPlan},
    collection_content::CollectionContent,
};
use crate::{
    datasource_service::{ImageFilesystemProbe, LvmDiscoverySource},
    source_runtime::{
        collection_input::{
            CollectionInput, MappedCollectionInput, MappedFactory, READ_RANGE_BYTES,
        },
        content::SourceContent,
        snapshot::SourceSnapshot,
    },
};

#[derive(Clone)]
pub struct FrozenCollectionSource {
    pub(super) source: LvmDiscoverySource,
    pub(super) content: CollectionInput,
    pub(super) factory: SharedReaderFactory,
    pub(super) permit: Arc<source_kernel::resources::ResourcePermit>,
    pub(super) reads: Option<Arc<crate::source_runtime::collection_input::MappedReads>>,
}

#[derive(Clone)]
pub struct ProbedCollectionSource {
    pub(super) frozen: FrozenCollectionSource,
    pub(super) snapshot: SourceSnapshot,
    pub(super) probe: ImageFilesystemProbe,
    pub(super) pv_infos: Vec<super::model::LvmPvDiscoveryInfo>,
    pub(super) md_members: Vec<crate::mdraid::MdRaidMemberPlan>,
    pub(super) btrfs_devices: Vec<(u64, fs_btrfs::BtrfsDeviceIdentity)>,
}

pub struct NativeCollectionProbe {
    pub probe: ImageFilesystemProbe,
    pub observations: Vec<domain::structure::NativeObservation>,
    pub btrfs_devices: Vec<(u64, fs_btrfs::BtrfsDeviceIdentity)>,
    pub lvm_members: Vec<String>,
    pub lvm_groups: std::collections::BTreeMap<String, Vec<String>>,
    pub probed: ProbedCollectionSource,
}

impl FrozenCollectionSource {
    pub fn virtual_disk(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        capture: &SourceCaptureRef,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        use crate::source_runtime::collection_input::VirtualDisk;
        let view = VirtualDisk::registered(connection, root, capture)?;
        let bytes = 4096
            + 2 * serde_json::to_vec(&view)
                .map_err(std::io::Error::other)?
                .len() as u64;
        let permit = source_kernel::resources::current_pool()
            .try_acquire(
                source_kernel::resources::Resources {
                    bytes,
                    metadata: bytes,
                    ..Default::default()
                },
                Some(cancel),
            )
            .map_err(source_kernel::resources::ResourceError::into_io)?;
        Self::from_identity(
            CollectionInput::Virtual(Box::new(view.clone())),
            Arc::new(view),
            Arc::new(permit),
        )
    }

    pub fn restrict(
        mut self,
        windows: &[domain::structure::ByteRange],
    ) -> Result<Self, CollectionPlanError> {
        use crate::source_runtime::collection_input::WindowFactory;
        if windows.is_empty() {
            return Err(CollectionPlanError::MemberMismatch);
        }
        if let CollectionInput::PhysicalManifest(content) = &self.content {
            self.factory = crate::source_runtime::SnapshotFactory::wrap(
                self.factory,
                Arc::new(content.clone()),
            );
        }
        self.content = CollectionInput::Window {
            input: Box::new(self.content),
            windows: windows.to_vec(),
        };
        self.content.validate()?;
        self.factory = WindowFactory::wrap(self.factory, windows);
        Ok(self)
    }

    pub fn source(&self) -> &LvmDiscoverySource {
        &self.source
    }

    pub fn content(&self) -> Result<&SourceContent, CollectionPlanError> {
        Ok(self.content.physical_manifest()?)
    }

    pub fn identity(&self) -> &CollectionInput {
        &self.content
    }

    pub fn identity_blake3(&self) -> Result<String, CollectionPlanError> {
        Ok(self.content.identity_blake3()?)
    }

    pub fn derived(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        capture: &SourceCaptureRef,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let mapped = MappedCollectionInput::registered(connection, root, capture)?;
        let (factory, reads, permit) = mapped.factory_with_reads(cancel)?;
        let content = CollectionInput::MappedVersion(Box::new(mapped));
        let mut frozen = Self::from_identity(content, factory, permit)?;
        frozen.reads = Some(reads);
        Ok(frozen)
    }

    pub fn restore_derived(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        capture: &SourceCaptureRef,
        identity_blake3: &str,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let frozen = Self::derived(connection, root, capture, cancel)?;
        if frozen.identity_blake3()? != identity_blake3 {
            return Err(CollectionPlanError::MemberMismatch);
        }
        Ok(frozen)
    }

    pub fn registered(
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        capture: &SourceCaptureRef,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        capture
            .validate()
            .map_err(|_| CollectionPlanError::MemberMismatch)?;
        let revisions = SourceRevisionRepo::new(connection);
        revisions
            .require_current(&capture.source)
            .map_err(database)?;
        let (_, revision) = revisions
            .current(&capture.source.case_id, &capture.source.source_id)
            .map_err(database)?;
        if revision.acquisition_id != capture.acquisition_id {
            return Err(CollectionPlanError::MemberMismatch);
        }
        collection::check_cancel(cancel)?;
        let (content, permit) = crate::source_runtime::content::load_registered_content(
            connection,
            root,
            &capture.source,
        )
        .map_err(database)?;
        collection::check_cancel(cancel)?;
        let id = domain::DataSourceId(capture.source.source_id.clone());
        let kind = DataSourceRepo::new(connection)
            .source_kind(&id)
            .map_err(database)?;
        let path = DataSourceRepo::new(connection)
            .source_path(&id)
            .map_err(database)?;
        let paths = crate::source_runtime::content::physical_backing_paths(
            connection,
            root,
            &capture.source,
        )
        .map_err(database)?;
        let snapshot = SourceSnapshot::capture(&paths)?;
        let metadata_identity = snapshot.metadata_identity();
        if content.logical_size != revision.logical_size
            || revision.metadata_identity.as_deref() != Some(metadata_identity.as_str())
            || content.metadata_identity() != metadata_identity
        {
            return Err(CollectionPlanError::MemberMismatch);
        }
        let factory = crate::source_runtime::factory::open_collection_factory_for_case(
            Path::new(&path),
            &kind,
            cancel,
            &capture.source.case_id,
        )?;
        Self::from_verified(content, factory, permit)
    }

    pub(crate) fn from_verified(
        content: SourceContent,
        factory: SharedReaderFactory,
        permit: source_kernel::resources::ResourcePermit,
    ) -> Result<Self, CollectionPlanError> {
        Self::from_identity(content.into(), factory, Arc::new(permit))
    }

    fn from_identity(
        content: CollectionInput,
        factory: SharedReaderFactory,
        permit: Arc<source_kernel::resources::ResourcePermit>,
    ) -> Result<Self, CollectionPlanError> {
        content.validate()?;
        factory.validate_snapshot()?;
        if factory.logical_size() != content.logical_size() {
            return Err(CollectionPlanError::MemberMismatch);
        }
        let path = Path::new(content.source_path()).canonicalize()?;
        if path != Path::new(content.source_path()) {
            return Err(CollectionPlanError::MemberMismatch);
        }
        Ok(Self {
            source: LvmDiscoverySource::new(path, content.source_kind().clone()),
            content,
            factory,
            permit,
            reads: None,
        })
    }

    pub fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.reads
            .as_ref()
            .map_or_else(Default::default, |reads| reads.metrics())
    }

    pub fn with_read_tracking(
        mut self,
        scope: source_kernel::source_runtime::SourceReadScope,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let reservation = source_kernel::resources::current_pool()
            .try_acquire(
                source_kernel::resources::Resources {
                    bytes: READ_RANGE_BYTES,
                    metadata: READ_RANGE_BYTES,
                    ..Default::default()
                },
                Some(cancel),
            )
            .map_err(source_kernel::resources::ResourceError::into_io)?;
        let (factory, reads) = MappedFactory::wrap(
            self.factory,
            scope,
            Arc::new((self.permit.clone(), reservation)),
        );
        self.factory = factory;
        self.reads = Some(reads);
        Ok(self)
    }

    pub fn read_ranges(
        &self,
    ) -> Result<Option<domain::structure::ByteRangeSet>, CollectionPlanError> {
        match &self.reads {
            Some(reads) => reads
                .ranges(self.content.logical_size())
                .map_err(CollectionPlanError::from),
            None => Ok(None),
        }
    }

    pub fn verify_read_ranges(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        batch: &source_kernel::source_runtime::VerificationBatch,
        cancel: &AtomicBool,
    ) -> Result<Option<Arc<source_kernel::source_runtime::ValidatedReceipt>>, CollectionPlanError>
    {
        use domain::structure::{ReadDemand, ReadIntent, ReadPriority, ReadVerification};
        let CollectionInput::MappedVersion(input) = self.content.base() else {
            return Ok(None);
        };
        let ranges = self
            .reads
            .as_ref()
            .ok_or(CollectionPlanError::MemberMismatch)?
            .ranges(input.logical_size)?
            .ok_or(CollectionPlanError::MemberMismatch)?;
        input.validate_stored(connection, root)?;
        let demand = ReadDemand::new(
            input.capture.source.clone(),
            input.version.mapping_digest.clone(),
            ReadIntent::MetadataInspection,
            ranges,
            ReadPriority::Normal,
            None,
            false,
            vec![self.identity_blake3()?],
            ReadVerification::ContentDigest,
        )
        .map_err(|error| CollectionPlanError::Io(std::io::Error::other(error)))?;
        crate::structure_access::verify_registered_access(
            connection,
            root,
            crate::structure_access::RegisteredAccessRequest {
                demand,
                file_id: None,
            },
            batch,
            "native-collection-mapped/1",
            None,
            false,
            cancel,
        )
        .map(Some)
        .map_err(|error| CollectionPlanError::Io(std::io::Error::other(error)))
    }
}

impl ImageCollectionPlan {
    pub fn from_probed(
        inputs: Vec<ProbedCollectionSource>,
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let preparation = source_kernel::resources::global_pool()
            .acquire_blocking(
                source_kernel::resources::Resources {
                    bytes: super::collection_memory::PREPARATION_BYTES,
                    metadata: super::collection_memory::RETAINED_BYTES,
                    catalogs: 1,
                    ..Default::default()
                },
                cancel,
            )
            .map_err(source_kernel::resources::ResourceError::into_io)?;
        let mut unique = HashSet::new();
        let mut sources = Vec::with_capacity(inputs.len());
        let mut snapshots = Vec::with_capacity(inputs.len());
        let mut frozen_inputs = Vec::with_capacity(inputs.len());
        let mut probes = Vec::with_capacity(inputs.len());
        let mut pv_infos = Vec::new();
        let mut md_members = Vec::new();
        let mut btrfs_devices = Vec::with_capacity(inputs.len());
        for probed in inputs {
            collection::check_cancel(cancel)?;
            if !unique.insert(probed.frozen.source.source_path.clone()) {
                return Err(CollectionPlanError::DuplicateIdentity);
            }
            probed.snapshot.validate()?;
            probed.frozen.factory.validate_snapshot()?;
            sources.push(probed.frozen.source.clone());
            snapshots.push(probed.snapshot);
            frozen_inputs.push(probed.frozen);
            probes.push(probed.probe);
            pv_infos.extend(probed.pv_infos);
            md_members.extend(probed.md_members);
            btrfs_devices.push(probed.btrfs_devices);
        }
        let snapshot = SourceSnapshot::merged(&snapshots);
        let content = CollectionContent::from_frozen(frozen_inputs)?;
        Self::finalize_inspected(
            super::collection::PreparedCollection {
                canonical: sources,
                source_snapshots: snapshots,
                snapshot,
                content,
            },
            (probes, pv_infos, md_members),
            Some(&btrfs_devices),
            preparation,
            cancel,
            std::time::Instant::now(),
        )
    }

    pub fn probe_frozen(
        input: FrozenCollectionSource,
        cancel: &AtomicBool,
    ) -> Result<NativeCollectionProbe, CollectionPlanError> {
        let frozen = input.clone();
        let source = input.source.clone();
        let snapshot = input.content.source_snapshot()?;
        let content = CollectionContent::from_frozen(vec![input])?;
        let (mut probes, pvs, members) =
            collection::inspect_sources(std::slice::from_ref(&source), &content, cancel)?;
        let probe = probes.pop().ok_or(CollectionPlanError::MemberMismatch)?;
        let lvm_members = pvs
            .iter()
            .map(|pv| super::source_identity::normalize_lvm_uuid_for_match(&pv.label.pv_uuid))
            .collect();
        let lvm_groups = pvs
            .iter()
            .filter_map(|pv| pv.volume_group.as_ref())
            .map(|group| {
                (
                    format!("lvm:{}", group.id),
                    group
                        .physical_volumes
                        .iter()
                        .map(|pv| super::source_identity::normalize_lvm_uuid_for_match(&pv.uuid))
                        .collect(),
                )
            })
            .collect();
        let mut observations =
            super::collection_observations::collect(std::slice::from_ref(&source), &pvs, &members)?;
        let mut devices = Vec::new();
        for candidate in &probe.candidates {
            if candidate.kind == crate::datasource_service::ImageFilesystemKind::Btrfs {
                let factory = content.factory(&source.source_path, &source.source_kind, cancel)?;
                devices.push((
                    candidate.offset,
                    fs_btrfs::inspect_device(
                        factory.open_reader_with_cancel(cancel)?,
                        candidate.offset,
                    )
                    .map_err(crate::btrfs_pool::BtrfsSourceError::from)?,
                ));
            }
        }
        snapshot.validate()?;
        let probed = ProbedCollectionSource {
            frozen,
            snapshot,
            probe: probe.clone(),
            pv_infos: pvs,
            md_members: members,
            btrfs_devices: devices.clone(),
        };
        Ok(NativeCollectionProbe {
            probe,
            observations: observations
                .pop()
                .ok_or(CollectionPlanError::MemberMismatch)?,
            btrfs_devices: devices,
            lvm_members,
            lvm_groups,
            probed,
        })
    }
}

fn database(error: persistence_sqlite::DbError) -> CollectionPlanError {
    CollectionPlanError::Io(std::io::Error::other(error))
}
