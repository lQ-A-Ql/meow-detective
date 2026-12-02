use std::sync::atomic::AtomicBool;

use domain::structure::ByteRange;
use fs_lvm::read_plan::{
    NativeLvRange, NativeLvReadPlan, NativeLvReadPlanError, NativeLvReadPlanLimits,
};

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
    let native = plan_pool_range(
        &pool,
        index,
        NativeLvRange::new(range.start(), range.length())?,
    )?;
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
    contents: &[crate::source_runtime::collection_input::CollectionInput],
    requested: ByteRange,
    cancel: &AtomicBool,
) -> Result<LvmRangePlan, LvmRangePlanError> {
    let (pool, index) = super::reader::validated_identity_pool(identity, contents, cancel)?;
    let native = plan_pool_range(
        &pool,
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

fn plan_pool_range(
    pool: &fs_lvm::LvmPool,
    index: usize,
    requested: NativeLvRange,
) -> Result<NativeLvReadPlan, NativeLvReadPlanError> {
    match pool.plan_volume_read(index, requested) {
        Err(NativeLvReadPlanError::MetadataReadRequired { demand }) => {
            pool.continue_thin_volume_read(&demand, NativeLvReadPlanLimits::STANDARD)
        }
        result => result,
    }
}

#[derive(Debug, thiserror::Error)]
pub enum LvmRangePlanError {
    #[error(transparent)]
    Plan(#[from] LvmPlanError),
    #[error(transparent)]
    Mapping(#[from] NativeLvReadPlanError),
}

#[cfg(test)]
#[path = "../../tests/unit/lvm_read_plan_thin.rs"]
mod tests;
