use std::{
    collections::HashSet,
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

use super::{discovery, expansion, model::LvmExpansionState, source_identity};
use crate::{
    datasource_service::{
        self, ImageFilesystemCandidate, ImageFilesystemProbe, LvmDiscoverySource,
    },
    source_runtime::snapshot::SourceSnapshot,
};

mod catalog_snapshot;
mod error;
mod windows;
pub use catalog_snapshot::ImageCollectionCatalogSnapshot;
pub use error::CollectionPlanError;

pub(super) struct PreparedCollection {
    pub(super) canonical: Vec<LvmDiscoverySource>,
    pub(super) source_snapshots: Vec<SourceSnapshot>,
    pub(super) snapshot: SourceSnapshot,
    pub(super) content: super::collection_content::CollectionContent,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ImageCollectionPlan {
    sources: Vec<LvmDiscoverySource>,
    probes: Vec<ImageFilesystemProbe>,
    snapshot: SourceSnapshot,
    source_snapshots: Vec<SourceSnapshot>,
    content: super::collection_content::CollectionContent,
    md_members: Vec<crate::mdraid::MdRaidMemberPlan>,
    observations: Vec<Vec<domain::structure::NativeObservation>>,
    logical_volumes: Vec<ImageFilesystemCandidate>,
    btrfs_pools: Vec<crate::btrfs_pool::BtrfsPoolPlan>,
    _memory: std::sync::Arc<super::collection_memory::PlanMemory>,
}

impl ImageCollectionPlan {
    pub fn prepare(
        sources: &[LvmDiscoverySource],
        cancel: &AtomicBool,
    ) -> Result<Self, CollectionPlanError> {
        let mut phase_started = std::time::Instant::now();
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
        let mut canonical = Vec::with_capacity(sources.len());
        for source in sources {
            check_cancel(cancel)?;
            let path = source.source_path.canonicalize()?;
            if !unique.insert(path.clone()) {
                return Err(CollectionPlanError::DuplicateIdentity);
            }
            canonical.push(LvmDiscoverySource::new(path, source.source_kind.clone()));
        }
        let content = super::collection_content::CollectionContent::capture(&canonical, cancel)?;
        let source_snapshots = canonical
            .iter()
            .map(|source| {
                content
                    .get(&source.source_path, &source.source_kind)
                    .and_then(|identity| {
                        identity
                            .physical_manifest()
                            .map(|content| content.snapshot.clone())
                            .map_err(CollectionPlanError::from)
                    })
            })
            .collect::<Result<Vec<_>, _>>()?;
        let snapshot = SourceSnapshot::merged(&source_snapshots);
        report_stage(&mut phase_started, "source-metadata");
        Self::inspect_prepared_from(
            canonical,
            source_snapshots,
            snapshot,
            content,
            preparation,
            cancel,
            phase_started,
        )
    }

    fn inspect_prepared_from(
        canonical: Vec<LvmDiscoverySource>,
        source_snapshots: Vec<SourceSnapshot>,
        snapshot: SourceSnapshot,
        content: super::collection_content::CollectionContent,
        preparation: source_kernel::resources::ResourcePermit,
        cancel: &AtomicBool,
        mut phase_started: std::time::Instant,
    ) -> Result<Self, CollectionPlanError> {
        let discovery = inspect_sources(&canonical, &content, cancel)?;
        report_stage(&mut phase_started, "partition-and-native-probes");
        Self::finalize_inspected(
            PreparedCollection {
                canonical,
                source_snapshots,
                snapshot,
                content,
            },
            discovery,
            None,
            preparation,
            cancel,
            phase_started,
        )
    }

    pub(super) fn finalize_inspected(
        prepared: PreparedCollection,
        (mut probes, pv_infos, mut md_members): SourceDiscovery,
        probed_btrfs: Option<&[Vec<(u64, fs_btrfs::BtrfsDeviceIdentity)>]>,
        preparation: source_kernel::resources::ResourcePermit,
        cancel: &AtomicBool,
        mut phase_started: std::time::Instant,
    ) -> Result<Self, CollectionPlanError> {
        let PreparedCollection {
            canonical,
            source_snapshots,
            snapshot,
            content,
        } = prepared;
        let load_input = |source: &LvmDiscoverySource| {
            Ok(content
                .get(&source.source_path, &source.source_kind)
                .map_err(|error| {
                    crate::btrfs_pool::BtrfsSourceError::Io(std::io::Error::other(error))
                })?
                .as_ref()
                .clone())
        };
        let btrfs_pools = match probed_btrfs {
            Some(devices) => crate::btrfs_pool::discover_from_identities(
                &canonical,
                &mut probes,
                devices,
                load_input,
                cancel,
            )?,
            None => crate::btrfs_pool::discover(&canonical, &mut probes, load_input, cancel)?,
        };
        report_stage(&mut phase_started, "btrfs-discovery");
        let mut warnings = Vec::new();
        for group in super::collection_groups::readable_groups(&pv_infos, &mut warnings)? {
            check_cancel(cancel)?;
            md_members.extend(expand_group(&canonical, &mut probes, group, &content)?);
        }
        report_stage(&mut phase_started, "logical-volume-expansion");
        for probe in &mut probes {
            probe.warnings.extend(warnings.iter().cloned());
        }
        let mut observations =
            super::collection_observations::collect(&canonical, &pv_infos, &md_members)?;
        crate::btrfs_pool::append_observations(&canonical, &btrfs_pools, &mut observations);
        let logical_volumes = take_logical_volumes(&mut probes);
        snapshot.validate()?;
        let memory = super::collection_memory::retain(
            preparation,
            &canonical,
            &probes,
            &snapshot,
            &md_members,
            &observations,
            &logical_volumes,
            &btrfs_pools,
        )?;
        report_stage(&mut phase_started, "observations-and-admission");
        Ok(Self {
            sources: canonical,
            probes,
            snapshot,
            source_snapshots,
            content,
            md_members,
            observations,
            logical_volumes,
            btrfs_pools,
            _memory: memory,
        })
    }

    pub fn content_fingerprint(&self) -> String {
        self.content.fingerprint()
    }

    pub fn native_observations(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<&[domain::structure::NativeObservation], CollectionPlanError> {
        self.validate_snapshot()?;
        let path = path.canonicalize()?;
        let index = self
            .sources
            .iter()
            .position(|source| source.source_path == path && source.source_kind == *kind)
            .ok_or(CollectionPlanError::MemberMismatch)?;
        Ok(&self.observations[index])
    }

    pub(super) fn validate_input_identity(&self, path: &Path) -> Result<(), CollectionPlanError> {
        let source = self
            .sources
            .iter()
            .find(|source| source.source_path == path)
            .ok_or(CollectionPlanError::MemberMismatch)?;
        self.content.get(path, &source.source_kind)?.validate()?;
        Ok(())
    }

    pub(crate) fn source_snapshot(
        &self,
        sources: &[LvmDiscoverySource],
    ) -> Result<SourceSnapshot, CollectionPlanError> {
        let snapshots = sources
            .iter()
            .map(|source| {
                self.sources
                    .iter()
                    .position(|known| {
                        known.source_path == source.source_path
                            && known.source_kind == source.source_kind
                    })
                    .map(|index| self.source_snapshots[index].clone())
                    .ok_or(CollectionPlanError::MemberMismatch)
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(SourceSnapshot::merged(&snapshots))
    }

    pub fn source_content(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<&crate::source_runtime::content::SourceContent, CollectionPlanError> {
        self.content
            .get(path, kind)
            .and_then(|identity| Ok(identity.physical_manifest()?))
    }

    pub fn source_input(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<&crate::source_runtime::collection_input::CollectionInput, CollectionPlanError>
    {
        self.content
            .get(path, kind)
            .map(|identity| identity.as_ref())
    }

    pub fn source_factory(
        &self,
        path: &Path,
        kind: &domain::DataSourceKind,
        cancel: &AtomicBool,
    ) -> Result<evidence_core::SharedReaderFactory, CollectionPlanError> {
        self.validate_snapshot()?;
        self.content.factory(path, kind, cancel)
    }

    pub(crate) fn md_members(&self) -> &[crate::mdraid::MdRaidMemberPlan] {
        &self.md_members
    }
    pub(super) fn contains_candidate(
        &self,
        candidate: &datasource_service::ImageFilesystemCandidate,
    ) -> bool {
        self.probes
            .iter()
            .any(|probe| probe.candidates.contains(candidate))
            || self.logical_volumes.contains(candidate)
    }

    pub(super) fn contains_lvm_identity(
        &self,
        identity: &datasource_service::LvmLogicalVolumeIdentity,
    ) -> bool {
        self.probes.iter().any(|probe| {
            probe
                .candidates
                .iter()
                .filter_map(|item| item.lvm_identity.as_ref())
                .chain(
                    probe
                        .partitions
                        .iter()
                        .filter_map(|item| item.lvm_identity.as_ref()),
                )
                .chain(
                    probe
                        .unsupported_volumes
                        .iter()
                        .filter_map(|item| item.lvm_identity.as_ref()),
                )
                .any(|known| known == identity)
        }) || self
            .logical_volumes
            .iter()
            .any(|candidate| candidate.lvm_identity.as_ref() == Some(identity))
    }

    pub fn validate_snapshot(&self) -> Result<(), CollectionPlanError> {
        self.snapshot.validate()?;
        Ok(())
    }

    pub fn member_probe(
        &self,
        index: usize,
        path: &Path,
        kind: &domain::DataSourceKind,
    ) -> Result<ImageFilesystemProbe, CollectionPlanError> {
        self.validate_snapshot()?;
        let source = self
            .sources
            .get(index)
            .ok_or(CollectionPlanError::MemberMismatch)?;
        if source.source_kind != *kind || source.source_path != path.canonicalize()? {
            return Err(CollectionPlanError::MemberMismatch);
        }
        Ok(self.probes[index].clone())
    }

    pub fn logical_volume_candidates(&self) -> &[ImageFilesystemCandidate] {
        &self.logical_volumes
    }

    pub fn btrfs_pools(&self) -> &[crate::btrfs_pool::BtrfsPoolPlan] {
        &self.btrfs_pools
    }
}

fn report_stage(started: &mut std::time::Instant, phase: &'static str) {
    tracing::info!(
        phase,
        elapsed_ms = started.elapsed().as_millis() as u64,
        "Collection preparation stage completed"
    );
    *started = std::time::Instant::now();
}

type SourceDiscovery = (
    Vec<ImageFilesystemProbe>,
    Vec<super::model::LvmPvDiscoveryInfo>,
    Vec<crate::mdraid::MdRaidMemberPlan>,
);

pub(super) fn inspect_sources(
    canonical: &[LvmDiscoverySource],
    content: &super::collection_content::CollectionContent,
    cancel: &AtomicBool,
) -> Result<SourceDiscovery, CollectionPlanError> {
    let mut probes = Vec::with_capacity(canonical.len());
    let mut pv_infos = Vec::new();
    let mut md_members = Vec::new();
    for source in canonical {
        let mut uuids = HashSet::new();
        check_cancel(cancel)?;
        let factory = content.factory(&source.source_path, &source.source_kind, cancel)?;
        let windows = content
            .get(&source.source_path, &source.source_kind)?
            .windows();
        let probe = windows::inspect(&factory, windows, cancel)?;
        let mut reader = factory.open_reader_with_cancel(cancel)?;
        for (_, candidate) in expansion::collect_lvm_candidates(&probe) {
            let info = discovery::inspect_lvm_pv_reader(
                &candidate,
                &source.source_path,
                &source.source_kind,
                &mut *reader,
            )
            .map_err(CollectionPlanError::PhysicalVolume)?;
            if !uuids.insert(source_identity::normalize_lvm_uuid_for_match(
                &info.label.pv_uuid,
            )) {
                return Err(CollectionPlanError::DuplicateIdentity);
            }
            pv_infos.push(info);
        }
        drop(reader);
        md_members.extend(crate::mdraid::discovery::direct_members(
            source, &probe, &factory, windows, cancel,
        )?);
        factory.validate_snapshot()?;
        probes.push(probe);
    }
    Ok((probes, pv_infos, md_members))
}

fn expand_group(
    sources: &[LvmDiscoverySource],
    probes: &mut [ImageFilesystemProbe],
    group: Vec<datasource_service::LvmPhysicalVolumeSource>,
    content: &super::collection_content::CollectionContent,
) -> Result<Vec<crate::mdraid::MdRaidMemberPlan>, CollectionPlanError> {
    let members = sources
        .iter()
        .enumerate()
        .filter(|(_, source)| {
            group.iter().any(|pv| {
                source_identity::lvm_source_matches(pv, &source.source_path, &source.source_kind)
            })
        })
        .map(|(index, _)| index)
        .collect::<Vec<_>>();
    let owner = members
        .iter()
        .copied()
        .min_by_key(|index| sources[*index].source_path.clone())
        .ok_or(CollectionPlanError::MemberMismatch)?;
    let source = &sources[owner];
    let indices = expansion::collect_lvm_candidates(&probes[owner]);
    let mut state = LvmExpansionState::default();
    expansion::expand_discovery_group(
        &mut probes[owner],
        &indices,
        &source.source_path,
        &source.source_kind,
        group.clone(),
        &mut state,
        Some(content),
    )?;
    let md_members = std::mem::take(&mut state.md_members);
    let expanded = !state.remove_indices.is_empty();
    expansion::apply_expansion_results(&mut probes[owner], state);
    if !expanded {
        return Ok(md_members);
    }
    for member in members {
        if member == owner {
            continue;
        }
        let source = &sources[member];
        let offsets = group
            .iter()
            .filter(|pv| {
                source_identity::lvm_source_matches(pv, &source.source_path, &source.source_kind)
            })
            .map(|pv| pv.offset)
            .collect::<Vec<_>>();
        expansion::mark_lvm_partitions_expanded(&mut probes[member], &offsets);
        probes[member].candidates.retain(|candidate| {
            candidate.kind != datasource_service::ImageFilesystemKind::LvmPool
                || !offsets.contains(&candidate.offset)
        });
    }
    Ok(md_members)
}

fn take_logical_volumes(probes: &mut [ImageFilesystemProbe]) -> Vec<ImageFilesystemCandidate> {
    let mut logical_volumes = Vec::new();
    for probe in probes {
        let (lvm_candidates, remaining): (Vec<_>, Vec<_>) =
            probe.candidates.drain(..).partition(|candidate| {
                candidate.source == datasource_service::ImageFilesystemSource::LvmLogicalVolume
            });
        probe.candidates = remaining;
        probe
            .partitions
            .retain(|partition| partition.lvm_identity.is_none());
        logical_volumes.extend(lvm_candidates);
    }
    logical_volumes
}

pub(super) fn check_cancel(cancel: &AtomicBool) -> Result<(), CollectionPlanError> {
    if cancel.load(Ordering::Acquire) {
        return Err(CollectionPlanError::Cancelled);
    }
    Ok(())
}
