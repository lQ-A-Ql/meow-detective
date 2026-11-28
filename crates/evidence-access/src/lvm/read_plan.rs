use std::sync::atomic::AtomicBool;

use domain::structure::ByteRange;
use fs_lvm::read_plan::{NativeLvRange, NativeLvReadPlan, NativeLvReadPlanError};

use super::plan::{LvmPlanError, LvmVolumePlan};

pub struct LvmRangePlan {
    pub native: NativeLvReadPlan,
    pub sources: Vec<LvmRangeSource>,
}

pub struct LvmRangeSource {
    pub source_path: String,
    pub pv_uuid: String,
    pub offset: u64,
}

pub fn plan_lvm_range(
    plan: &LvmVolumePlan,
    range: ByteRange,
    cancel: &AtomicBool,
) -> Result<LvmRangePlan, LvmRangePlanError> {
    let (pool, index) = super::reader::validated_pool(plan, cancel)?;
    let native =
        pool.plan_volume_read(index, NativeLvRange::new(range.start(), range.length())?)?;
    Ok(LvmRangePlan {
        native,
        sources: plan
            .sources
            .iter()
            .map(|source| LvmRangeSource {
                source_path: source.source_path.clone(),
                pv_uuid: source.pv_uuid.clone(),
                offset: source.offset,
            })
            .collect(),
    })
}

pub(crate) fn plan_lvm_identity_range(
    identity: &crate::datasource_service::LvmLogicalVolumeIdentity,
    contents: &[crate::source_runtime::content::SourceContent],
    requested: ByteRange,
    cancel: &AtomicBool,
) -> Result<LvmRangePlan, LvmRangePlanError> {
    let (pool, index) = super::reader::validated_identity_pool(identity, contents, cancel)?;
    let native = pool.plan_volume_read(
        index,
        NativeLvRange::new(requested.start(), requested.length())?,
    )?;
    let sources = identity
        .pv_sources
        .iter()
        .map(|source| LvmRangeSource {
            source_path: source.source_path.clone(),
            pv_uuid: source.pv_uuid.clone(),
            offset: source.offset,
        })
        .collect();
    Ok(LvmRangePlan { native, sources })
}

#[derive(Debug, thiserror::Error)]
pub enum LvmRangePlanError {
    #[error(transparent)]
    Plan(#[from] LvmPlanError),
    #[error(transparent)]
    Mapping(#[from] NativeLvReadPlanError),
}
