use std::{collections::BTreeSet, io};

use super::{
    read_plan::{MdReadPlanError, MdRecoveryAlgorithm, MdRecoveryPlan, MD_READ_PLAN_VERSION},
    reader::{rebuild_recovery_range, recovery_slot_role},
    MAX_MD_DEVICES, SECTOR_SIZE,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NativeRecoveryBranch {
    Direct,
    Xor,
    Raid6P,
    Raid6Q,
    Raid6Pq,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeRecoverySelection {
    pub branch: NativeRecoveryBranch,
    /// Native slots consumed by the successful branch, in consumption order.
    /// A successful target retry contains only the target slot.
    pub helper_slots: Vec<u32>,
}

/// Recover one native step from actual helper read results, indexed by native slot.
/// Omitted helpers and `None` results are unavailable; successful target retries are
/// retained. Every supplied buffer and declared helper must match `output.len()`.
pub fn recover_range(
    recovery: &MdRecoveryPlan,
    inputs: &[(u32, Option<Vec<u8>>)],
    output: &mut [u8],
) -> io::Result<()> {
    recover_range_with_selection(recovery, inputs, output).map(|_| ())
}

/// Returns the inputs selected by the same native execution that produced `output`.
pub fn recover_range_with_selection(
    recovery: &MdRecoveryPlan,
    inputs: &[(u32, Option<Vec<u8>>)],
    output: &mut [u8],
) -> io::Result<NativeRecoverySelection> {
    let count = validate_parameters(recovery, output.len())?;
    let helpers = validate_helpers(recovery, count, output.len())?;
    if inputs.len() > helpers.len() {
        return Err(MdReadPlanError::InvalidMapping.into());
    }
    let mut columns = vec![None; count];
    let mut seen = BTreeSet::new();
    for (slot, bytes) in inputs {
        if !helpers.contains(slot) || !seen.insert(*slot) {
            return Err(MdReadPlanError::InvalidMapping.into());
        }
        if bytes
            .as_ref()
            .is_some_and(|bytes| bytes.len() != output.len())
        {
            return Err(MdReadPlanError::InvalidRange.into());
        }
        columns[*slot as usize] = bytes.clone();
    }
    rebuild_recovery_range(&recovery.parameters, &columns, output)?
        .ok_or_else(|| MdReadPlanError::InvalidMapping.into())
}

fn validate_parameters(recovery: &MdRecoveryPlan, length: usize) -> io::Result<usize> {
    if recovery.algorithm_version != MD_READ_PLAN_VERSION {
        return Err(MdReadPlanError::Unsupported("native recovery algorithm version").into());
    }
    let parameters = &recovery.parameters;
    let parity = match (parameters.level, recovery.algorithm) {
        (4 | 5, MdRecoveryAlgorithm::Xor) => 1,
        (6, MdRecoveryAlgorithm::Raid6Pq) => 2,
        _ => return Err(MdReadPlanError::InvalidMapping.into()),
    };
    let layout = match parameters.level {
        4 => parameters.layout == 0,
        5 => matches!(parameters.layout, 0..=5),
        6 => matches!(parameters.layout, 0..=5 | 8..=10 | 16..=20),
        _ => false,
    };
    if !layout
        || parameters.raid_disks > MAX_MD_DEVICES
        || parameters.raid_disks <= parity
        || parameters.data_disks != parameters.raid_disks - parity
        || parameters.level == 6 && parameters.data_disks > 255
        || parameters.target_slot >= parameters.raid_disks
        || parameters.p_slot >= parameters.raid_disks
        || parameters
            .q_slot
            .is_some_and(|slot| slot >= parameters.raid_disks)
        || parameters.chunk_bytes == 0
        || !parameters.chunk_bytes.is_multiple_of(SECTOR_SIZE)
        || parameters.within_chunk >= parameters.chunk_bytes
        || length == 0
    {
        return Err(MdReadPlanError::InvalidMapping.into());
    }
    let length = u64::try_from(length).map_err(|_| MdReadPlanError::InvalidRange)?;
    if parameters
        .within_chunk
        .checked_add(length)
        .is_none_or(|end| end > parameters.chunk_bytes)
        || parameters
            .row
            .checked_mul(parameters.chunk_bytes)
            .and_then(|start| start.checked_add(parameters.within_chunk))
            .and_then(|start| start.checked_add(length))
            .is_none()
    {
        return Err(MdReadPlanError::InvalidRange.into());
    }
    Ok(parameters.raid_disks as usize)
}

fn validate_helpers(
    recovery: &MdRecoveryPlan,
    count: usize,
    length: usize,
) -> io::Result<BTreeSet<u32>> {
    if recovery.helpers.len() > count || recovery.missing_slots.len() > count {
        return Err(MdReadPlanError::InvalidMapping.into());
    }
    let mut slots = BTreeSet::new();
    for helper in &recovery.helpers {
        if helper.input.slot as usize >= count || !slots.insert(helper.input.slot) {
            return Err(MdReadPlanError::InvalidMapping.into());
        }
        if helper.input.length != length as u64
            || helper
                .input
                .source_offset
                .checked_add(helper.input.length)
                .is_none()
        {
            return Err(MdReadPlanError::InvalidRange.into());
        }
        if recovery_slot_role(&recovery.parameters, helper.input.slot).as_ref()
            != Some(&helper.role)
        {
            return Err(MdReadPlanError::InvalidMapping.into());
        }
    }
    let mut missing = BTreeSet::new();
    for slot in &recovery.missing_slots {
        if *slot as usize >= count || slots.contains(slot) || !missing.insert(*slot) {
            return Err(MdReadPlanError::InvalidMapping.into());
        }
    }
    if slots.len() + missing.len() != count {
        return Err(MdReadPlanError::InvalidMapping.into());
    }
    Ok(slots)
}
