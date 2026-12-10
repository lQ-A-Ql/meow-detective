use super::{read_member, MdRaidMember, MdRaidMemberMetadata};
use crate::mdraid::read_plan::{self, MdReadOperation, MdReadPlanError, MdReadStep};

pub(super) struct MirrorState {
    pub(super) size: u64,
}

impl MirrorState {
    pub(super) fn map_piece(
        &self,
        members: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        logical: u64,
        length: u64,
    ) -> Result<MdReadStep, MdReadPlanError> {
        let count = self
            .size
            .checked_sub(logical)
            .ok_or(MdReadPlanError::InvalidRange)?
            .min(length);
        let copies = slots
            .iter()
            .enumerate()
            .filter(|(_, member)| member.is_some())
            .map(|(slot, _)| read_plan::leaf(members, slots, slot, logical, count))
            .collect::<Result<Vec<_>, _>>()?;
        let preferred_slot = copies.first().ok_or(MdReadPlanError::InvalidMapping)?.slot;
        Ok(MdReadStep {
            logical_start: logical,
            length: count,
            operation: MdReadOperation::CompareReadableReplicas {
                preferred_slot,
                copies,
            },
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
        let step = self.map_piece(metadata, slots, logical, output.len() as u64)?;
        let MdReadOperation::CompareReadableReplicas { copies, .. } = step.operation else {
            unreachable!("RAID1 mapping must select replica comparisons");
        };
        let count = step.length as usize;
        let mut last_error = None;
        let mut first_read = false;
        let mut candidate = vec![0; count];
        for copy in copies {
            match read_member(
                members,
                slots,
                copy.slot as usize,
                copy.source_offset,
                &mut candidate,
            ) {
                Ok(()) if first_read && output[..count] != candidate => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "RAID1 readable replicas disagree",
                    ));
                }
                Ok(()) => {
                    output[..count].copy_from_slice(&candidate);
                    first_read = true;
                }
                Err(error) => last_error = Some(error),
            }
        }
        if first_read {
            return Ok(count);
        }
        Err(last_error.unwrap_or_else(|| std::io::Error::other("RAID1 has no readable mirror")))
    }
}
