use super::{read_member, MdRaidError, MdRaidMember, MdRaidMemberMetadata};
use crate::mdraid::read_plan::{self, MdReadOperation, MdReadPlanError, MdReadStep};

pub(super) struct LinearState {
    starts: Vec<(u64, usize)>,
    size: u64,
}

impl LinearState {
    pub(super) fn new(geometry: &[super::RaidMemberGeometry]) -> Result<Self, MdRaidError> {
        let mut starts = Vec::with_capacity(geometry.len());
        let mut logical = 0u64;
        for member in geometry {
            starts.push((logical, member.slot as usize));
            logical = logical
                .checked_add(member.data_size_bytes)
                .ok_or(MdRaidError::SizeOverflow)?;
        }
        Ok(Self {
            starts,
            size: logical,
        })
    }

    pub(super) fn map_piece(
        &self,
        members: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        logical: u64,
        length: u64,
    ) -> Result<MdReadStep, MdReadPlanError> {
        let (index, &(start, slot)) = self
            .starts
            .iter()
            .enumerate()
            .rev()
            .find(|(_, (start, _))| logical >= *start)
            .ok_or(MdReadPlanError::InvalidRange)?;
        let next = self
            .starts
            .get(index + 1)
            .map_or(self.size, |(start, _)| *start);
        let count = next
            .checked_sub(logical)
            .ok_or(MdReadPlanError::InvalidRange)?
            .min(length);
        let input = read_plan::leaf(members, slots, slot, logical - start, count)?;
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
        logical: u64,
        output: &mut [u8],
    ) -> std::io::Result<usize> {
        let mut total = 0usize;
        while total < output.len() {
            let step = self.map_piece(
                metadata,
                slots,
                logical + total as u64,
                (output.len() - total) as u64,
            )?;
            let MdReadOperation::Direct { input } = step.operation else {
                unreachable!("linear mapping must select a direct member");
            };
            let count = step.length as usize;
            read_member(
                members,
                slots,
                input.slot as usize,
                input.source_offset,
                &mut output[total..total + count],
            )?;
            total += count;
        }
        Ok(total)
    }
}
