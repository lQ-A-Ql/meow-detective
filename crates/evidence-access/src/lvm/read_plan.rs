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
    pub windows: Vec<ByteRange>,
}

pub fn plan_lvm_range(
    plan: &LvmVolumePlan,
    range: ByteRange,
    cancel: &AtomicBool,
) -> Result<LvmRangePlan, LvmRangePlanError> {
    let (metadata, index) = super::validated_mapping::volume(plan, cancel, None)?;
    let native = plan_pool_range(
        &metadata,
        index,
        NativeLvRange::new(range.start(), range.length())?,
        cancel,
    )?;
    metadata.validate().map_err(LvmPlanError::from)?;
    Ok(LvmRangePlan {
        native,
        sources: plan
            .sources
            .iter()
            .map(|source| LvmRangeSource {
                source_path: source.source_path.clone(),
                pv_uuid: source.pv_uuid.clone(),
                offset: source.offset,
                windows: source.content.windows().to_vec(),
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
    let (metadata, index) = super::validated_mapping::identity(identity, contents, cancel, None)?;
    let native = plan_pool_range(
        &metadata,
        index,
        NativeLvRange::new(requested.start(), requested.length())?,
        cancel,
    )?;
    metadata.validate().map_err(LvmPlanError::from)?;
    let sources = identity
        .pv_sources
        .iter()
        .map(|source| {
            let content = contents
                .iter()
                .find(|input| input.source_path() == source.source_path)
                .ok_or(LvmPlanError::InvalidContentIdentity)?;
            Ok(LvmRangeSource {
                source_path: source.source_path.clone(),
                pv_uuid: source.pv_uuid.clone(),
                offset: source.offset,
                windows: content.windows().to_vec(),
            })
        })
        .collect::<Result<_, LvmPlanError>>()?;
    Ok(LvmRangePlan { native, sources })
}

fn plan_pool_range(
    metadata: &std::sync::Arc<super::mapping_cache::Mapping>,
    index: usize,
    requested: NativeLvRange,
    cancel: &AtomicBool,
) -> Result<NativeLvReadPlan, LvmRangePlanError> {
    match metadata.plan_volume_read(index, requested) {
        Err(NativeLvReadPlanError::MetadataReadRequired { demand }) => {
            let pool = metadata
                .reopen(cancel, None, None)
                .map_err(LvmPlanError::from)?;
            Ok(pool.continue_thin_volume_read(&demand, NativeLvReadPlanLimits::STANDARD)?)
        }
        result => Ok(result?),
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
