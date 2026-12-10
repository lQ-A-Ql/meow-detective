use super::{read_member, MdRaidError, MdRaidMember, MdRaidMemberMetadata};
use crate::mdraid::read_plan::{self, MdReadOperation, MdReadPlanError, MdReadStep};

pub(super) struct Raid0State {
    zones: Vec<Raid0Zone>,
    chunk_bytes: u64,
    layout: u32,
}

struct Raid0Zone {
    logical_start: u64,
    logical_end: u64,
    device_start: u64,
    slots: Vec<u32>,
}

impl Raid0State {
    pub(super) fn new(
        geometry: &[super::RaidMemberGeometry],
        layout: u32,
        chunk_bytes: u64,
    ) -> Result<Self, MdRaidError> {
        let zones = build_zones(geometry, chunk_bytes)?;
        Ok(Self {
            zones,
            chunk_bytes,
            layout,
        })
    }

    pub(super) fn map_piece(
        &self,
        members: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        logical: u64,
        length: u64,
    ) -> Result<MdReadStep, MdReadPlanError> {
        let zone = self
            .zones
            .iter()
            .find(|zone| logical >= zone.logical_start && logical < zone.logical_end)
            .ok_or(MdReadPlanError::InvalidRange)?;
        let zone_logical = logical - zone.logical_start;
        let stripe = zone_logical / self.chunk_bytes;
        let within = zone_logical % self.chunk_bytes;
        let selected = if self.layout == 1 {
            logical / self.chunk_bytes
        } else {
            stripe
        };
        let index = (selected % zone.slots.len() as u64) as usize;
        let slot = zone.slots[index] as usize;
        let member_chunk = stripe / zone.slots.len() as u64;
        let relative = member_chunk
            .checked_mul(self.chunk_bytes)
            .and_then(|offset| offset.checked_add(zone.device_start))
            .and_then(|offset| offset.checked_add(within))
            .ok_or(MdReadPlanError::Overflow)?;
        let count = (self.chunk_bytes - within)
            .min(zone.logical_end - logical)
            .min(length);
        let input = read_plan::leaf(members, slots, slot, relative, count)?;
        Ok(MdReadStep {
            logical_start: logical,
            length: count,
            operation: MdReadOperation::Direct { input },
        })
    }

    pub(super) fn read(
        &mut self,
        members: &mut [MdRaidMember],
        metadata: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        mut logical: u64,
        output: &mut [u8],
    ) -> std::io::Result<usize> {
        let mut total = 0usize;
        while total < output.len() {
            let step = self.map_piece(metadata, slots, logical, (output.len() - total) as u64)?;
            let MdReadOperation::Direct { input } = step.operation else {
                unreachable!("RAID0 mapping must select a direct member");
            };
            let count = step.length as usize;
            read_member(
                members,
                slots,
                input.slot as usize,
                input.source_offset,
                &mut output[total..total + count],
            )?;
            logical += count as u64;
            total += count;
        }
        Ok(total)
    }
}

fn build_zones(
    geometry: &[super::RaidMemberGeometry],
    chunk_bytes: u64,
) -> Result<Vec<Raid0Zone>, MdRaidError> {
    let mut thresholds = geometry
        .iter()
        .map(|member| member.data_size_bytes / chunk_bytes.max(1) * chunk_bytes.max(1))
        .collect::<Vec<_>>();
    thresholds.sort_unstable();
    thresholds.dedup();
    let mut zones = Vec::new();
    let mut device_start = 0u64;
    let mut logical_start = 0u64;
    for threshold in thresholds {
        let slots = geometry
            .iter()
            .filter(|member| {
                member.data_size_bytes / chunk_bytes.max(1) * chunk_bytes.max(1) >= threshold
            })
            .map(|member| member.slot)
            .collect::<Vec<_>>();
        if slots.is_empty() || threshold <= device_start {
            continue;
        }
        let logical_end = logical_start
            .checked_add(
                (threshold - device_start)
                    .checked_mul(slots.len() as u64)
                    .ok_or(MdRaidError::SizeOverflow)?,
            )
            .ok_or(MdRaidError::SizeOverflow)?;
        zones.push(Raid0Zone {
            logical_start,
            logical_end,
            device_start,
            slots,
        });
        logical_start = logical_end;
        device_start = threshold;
    }
    if zones.is_empty() || chunk_bytes == 0 {
        return Err(MdRaidError::InvalidChunkSize);
    }
    Ok(zones)
}

pub(super) fn logical_size(
    geometry: &[super::RaidMemberGeometry],
    chunk_bytes: u64,
) -> Result<u64, MdRaidError> {
    Ok(build_zones(geometry, chunk_bytes)?
        .last()
        .map(|zone| zone.logical_end)
        .unwrap_or_default())
}
