use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc, Mutex},
};

use fs_lvm::mdraid::{MdRaidLayout, MdRaidMemberMetadata};

use super::{MdRaidArrayPlan, MdRaidPlanError};

#[derive(Default)]
pub(crate) struct MdReadPlanCache(Mutex<BTreeMap<String, Arc<ValidatedLayout>>>);

struct ValidatedLayout {
    layout: MdRaidLayout,
    _permit: source_kernel::resource_budget::ResourcePermit,
}

#[derive(Debug, thiserror::Error)]
pub(crate) enum MdRangePlanError {
    #[error(transparent)]
    Preparation(#[from] MdRaidPlanError),
    #[error(transparent)]
    Mapping(#[from] fs_lvm::mdraid::read_plan::MdReadPlanError),
}

pub(crate) fn plan_range(
    plan: &MdRaidArrayPlan,
    requested: domain::structure::ByteRange,
    cancel: &AtomicBool,
    cache: &MdReadPlanCache,
) -> Result<fs_lvm::mdraid::read_plan::MdReadPlan, MdRangePlanError> {
    super::check_cancel(cancel)?;
    super::validate_source_snapshot(plan)?;
    super::content::validate_content_bindings(plan)?;
    let fingerprint = super::mdraid_array_fingerprint(plan)?;
    let layout = {
        let mut layouts = cache.0.lock().map_err(|_| {
            MdRaidPlanError::from(std::io::Error::other("MD read plan cache is poisoned"))
        })?;
        match layouts.entry(fingerprint) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.get().clone(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                entry.insert(prepare(plan, cancel)?).clone()
            }
        }
    };
    let native = layout
        .layout
        .plan_range(requested.start(), requested.length())?;
    super::validate_source_snapshot(plan)?;
    super::check_cancel(cancel)?;
    Ok(native)
}

fn prepare(
    plan: &MdRaidArrayPlan,
    cancel: &AtomicBool,
) -> Result<Arc<ValidatedLayout>, MdRaidPlanError> {
    let bytes = serde_json::to_vec(plan)?
        .len()
        .checked_mul(2)
        .and_then(|bytes| bytes.checked_add(plan.members.len().checked_mul(4096)?))
        .and_then(|bytes| bytes.checked_add(plan.raid_disks as usize * 32 + 4096))
        .ok_or(fs_lvm::mdraid::MdRaidError::SizeOverflow)? as u64;
    let permit = source_kernel::resource_budget::current_pool()
        .acquire(
            source_kernel::resource_budget::Resources {
                bytes,
                metadata: bytes,
                ..Default::default()
            },
            Some(cancel),
        )
        .map_err(source_kernel::resource_budget::ResourceError::into_io)?;
    let mut members = Vec::with_capacity(plan.members.len());
    for member in &plan.members {
        super::check_cancel(cancel)?;
        let mut reader = super::open_member_reader(plan, &member.origin, cancel, None)?;
        let reader_size = reader.info().size;
        let current = fs_lvm::mdraid::probe_superblock(&mut *reader, reader_size)
            .ok_or_else(|| {
                fs_lvm::mdraid::MdRaidError::MetadataConflict(
                    "member metadata is no longer readable".to_string(),
                )
            })?
            .superblock;
        if current != member.superblock {
            return Err(fs_lvm::mdraid::MdRaidError::MetadataConflict(
                "member metadata changed since the read plan was created".to_string(),
            )
            .into());
        }
        members.push(MdRaidMemberMetadata {
            superblock: current,
            reader_size,
        });
    }
    let layout = MdRaidLayout::new(members)?;
    super::validate_source_snapshot(plan)?;
    super::check_cancel(cancel)?;
    Ok(Arc::new(ValidatedLayout {
        layout,
        _permit: permit,
    }))
}
