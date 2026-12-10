use std::io::{Read, Seek};
use std::sync::{atomic::AtomicBool, Arc};

use evidence_core::{reader::ReaderInfo, EvidenceReader};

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
    let (metadata, index) = super::validated_mapping::volume(plan, cancel, scope.clone())?;
    let pool = metadata.reopen(cancel, scope, None)?;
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

fn validated_identity_pool_scoped(
    identity: &crate::datasource_service::LvmLogicalVolumeIdentity,
    contents: &[crate::source_runtime::collection_input::CollectionInput],
    cancel: &AtomicBool,
    scope: Option<Arc<dyn evidence_core::reader::ReaderAllocationScope>>,
) -> Result<(Arc<super::mapping_cache::SharedLvmPool>, usize), LvmPlanError> {
    check_cancel(cancel)?;
    let (metadata, index) =
        super::validated_mapping::identity(identity, contents, cancel, scope.clone())?;
    let pool = metadata.reopen(cancel, scope, None)?;
    check_cancel(cancel)?;
    Ok((pool, index))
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
    (1024 * 1024_u64).saturating_mul(plan.sources.len() as u64) + manifest
}

fn check_cancel(cancel: &AtomicBool) -> Result<(), LvmPlanError> {
    if cancel.load(std::sync::atomic::Ordering::Acquire) {
        Err(LvmPlanError::Cancelled)
    } else {
        Ok(())
    }
}
