use std::io::{Read, Seek};
use std::sync::{atomic::AtomicBool, Arc};

use evidence_core::{reader::ReaderInfo, EvidenceReader};

use crate::source_runtime::content::CONTENT_CHUNK_BYTES;

use super::plan::{LvmPlanError, LvmVolumePlan};

pub struct LvmVolumeReader {
    inner: Box<dyn EvidenceReader>,
}

impl Read for LvmVolumeReader {
    fn read(&mut self, output: &mut [u8]) -> std::io::Result<usize> {
        let result = self.inner.read(output);
        if result.is_err() {
            output.fill(0);
        }
        result
    }
}

impl Seek for LvmVolumeReader {
    fn seek(&mut self, position: std::io::SeekFrom) -> std::io::Result<u64> {
        self.inner.seek(position)
    }
}

impl EvidenceReader for LvmVolumeReader {
    fn validate_read_scope(&self) -> std::io::Result<()> {
        self.inner.validate_read_scope()
    }

    fn info(&self) -> &ReaderInfo {
        self.inner.info()
    }

    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        self.inner.read_metrics()
    }

    fn configure_content_scan(&mut self) {
        self.inner.configure_content_scan();
    }

    fn reserve_work(
        &self,
        bytes: u64,
    ) -> std::io::Result<Option<Arc<dyn evidence_core::reader::ReaderResourceHold>>> {
        self.inner.reserve_work(bytes)
    }

    fn preferred_read_granularity(&self) -> usize {
        self.inner.preferred_read_granularity()
    }
}

pub fn open_lvm_reader(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
) -> Result<LvmVolumeReader, LvmPlanError> {
    open_lvm_reader_scoped(plan, cancel, None)
}

pub(crate) fn open_lvm_reader_scoped(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<LvmVolumeReader, LvmPlanError> {
    let (pool, index) = validated_pool_scoped(plan, cancel, scope)?;
    Ok(LvmVolumeReader {
        inner: pool.open_volume(index)?,
    })
}

pub(super) fn validated_pool(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
) -> Result<(Arc<super::mapping_cache::SharedLvmPool>, usize), LvmPlanError> {
    validated_pool_scoped(plan, cancel, None)
}

fn validated_pool_scoped(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<(Arc<super::mapping_cache::SharedLvmPool>, usize), LvmPlanError> {
    check_cancel(cancel)?;
    plan.validate()?;
    plan.source_snapshot.validate()?;
    let sources = plan
        .sources
        .iter()
        .map(
            |source| crate::datasource_service::LvmPhysicalVolumeSource {
                source_path: source.source_path.clone(),
                source_kind: Some(source.source_kind.clone()),
                pv_uuid: source.pv_uuid.clone(),
                offset: source.offset,
                pv_name: None,
            },
        )
        .collect::<Vec<_>>();
    let pool = super::mapping_cache::open(
        &sources,
        |source| {
            plan.sources
                .iter()
                .find(|known| {
                    known.source_path == source.source_path && known.offset == source.offset
                })
                .map(|known| known.content.clone())
                .ok_or_else(|| std::io::Error::other("LVM physical source is missing"))
        },
        cancel,
        scope,
        None,
    )?;
    let volume_group = pool.volume_group();
    if crate::datasource_service::normalize_lvm_uuid_for_match(&volume_group.id)
        != crate::datasource_service::normalize_lvm_uuid_for_match(&plan.vg_uuid)
        || volume_group.seqno != plan.vg_seqno
    {
        return Err(LvmPlanError::SourceContentChanged);
    }
    let index = volume_group
        .logical_volumes
        .iter()
        .position(|volume| {
            crate::datasource_service::normalize_lvm_uuid_for_match(&volume.uuid)
                == crate::datasource_service::normalize_lvm_uuid_for_match(&plan.lv_uuid)
        })
        .ok_or(LvmPlanError::SourceContentChanged)?;
    let volume = &volume_group.logical_volumes[index];
    if volume.size_bytes != plan.logical_size
        || super::plan::segment_digest(volume_group, volume)? != plan.segment_sha256
    {
        return Err(LvmPlanError::SourceContentChanged);
    }
    check_cancel(cancel)?;
    Ok((pool, index))
}

pub fn open_lvm_volume_reader(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
) -> Result<Box<dyn EvidenceReader>, LvmPlanError> {
    Ok(Box::new(open_lvm_reader(plan, cancel)?))
}

pub(crate) fn open_lvm_identity_reader(
    identity: &crate::datasource_service::LvmLogicalVolumeIdentity,
    contents: &[crate::source_runtime::collection_input::CollectionInput],
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<Box<dyn EvidenceReader>, LvmPlanError> {
    let (pool, index) = validated_identity_pool_scoped(identity, contents, cancel, scope)?;
    Ok(pool.open_volume(index)?)
}

pub(super) fn validated_identity_pool(
    identity: &crate::datasource_service::LvmLogicalVolumeIdentity,
    contents: &[crate::source_runtime::collection_input::CollectionInput],
    cancel: &AtomicBool,
) -> Result<(Arc<super::mapping_cache::SharedLvmPool>, usize), LvmPlanError> {
    validated_identity_pool_scoped(identity, contents, cancel, None)
}

fn validated_identity_pool_scoped(
    identity: &crate::datasource_service::LvmLogicalVolumeIdentity,
    contents: &[crate::source_runtime::collection_input::CollectionInput],
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<(Arc<super::mapping_cache::SharedLvmPool>, usize), LvmPlanError> {
    check_cancel(cancel)?;
    let pool = super::mapping_cache::open(
        &identity.pv_sources,
        |source| {
            contents
                .iter()
                .find(|content| {
                    content.source_path() == source.source_path
                        && source.source_kind.as_ref() == Some(content.source_kind())
                })
                .cloned()
                .ok_or_else(|| std::io::Error::other("LVM source content is absent"))
        },
        cancel,
        scope,
        None,
    )?;
    let index = pool.volume_index(&identity.vg_uuid, &identity.lv_uuid)?;
    check_cancel(cancel)?;
    Ok((pool, index))
}

pub fn verify_lvm_source_content(
    plan: &LvmVolumePlan,
    cancel: &AtomicBool,
) -> Result<(), LvmPlanError> {
    plan.validate()?;
    plan.source_snapshot.validate()?;
    for source in &plan.sources {
        source.content.verify(cancel)?;
    }
    plan.source_snapshot.validate()?;
    Ok(())
}

pub fn lvm_reader_content_bytes(plan: &LvmVolumePlan) -> u64 {
    let manifest = plan
        .sources
        .iter()
        .map(|source| {
            serde_json::to_vec(&source.content)
                .expect("serializable native input")
                .len() as u64
                * 2
        })
        .sum::<u64>();
    (CONTENT_CHUNK_BYTES as u64).saturating_mul(plan.sources.len() as u64) + manifest
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), LvmPlanError> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        Err(LvmPlanError::Cancelled)
    } else {
        Ok(())
    }
}
