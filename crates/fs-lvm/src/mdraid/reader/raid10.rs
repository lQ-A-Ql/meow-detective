use super::{read_member, MdRaidError, MdRaidMember, MdRaidMemberMetadata};
use crate::mdraid::read_plan::{self, MdReadLeaf, MdReadOperation, MdReadPlanError, MdReadStep};

pub fn raid10_copy_slots(
    metadata: &super::super::MdRaidSuperblock,
    device_bytes: u64,
) -> Result<(u64, Vec<Vec<u64>>), MdRaidError> {
    let geometry = Geometry::new(
        metadata.layout,
        u64::from(metadata.raid_disks),
        metadata.chunk_bytes()?,
        device_bytes,
    )?;
    let groups = (1..=geometry.raid_disks)
        .find(|n| (n * geometry.near).is_multiple_of(geometry.raid_disks))
        .expect("a complete rotation always repeats the first slot")
        .min(geometry.logical_size / geometry.chunk_bytes);
    let slots = (0..groups)
        .map(|index| {
            Ok(geometry
                .copies(index)?
                .into_iter()
                .map(|(slot, _)| slot as u64)
                .collect())
        })
        .collect::<Result<_, MdRaidError>>()?;
    Ok((geometry.logical_size, slots))
}

pub(super) struct Raid10State {
    geometry: Geometry,
}

impl Raid10State {
    pub(super) fn new(
        layout: u32,
        raid_disks: u64,
        chunk_bytes: u64,
        device_bytes: u64,
    ) -> Result<Self, MdRaidError> {
        Ok(Self {
            geometry: Geometry::new(layout, raid_disks, chunk_bytes, device_bytes)?,
        })
    }

    pub(super) fn logical_size(&self) -> u64 {
        self.geometry.logical_size
    }

    pub(super) fn covered_by(&self, slots: &[u64]) -> Result<bool, MdRaidError> {
        self.geometry.covered_by(slots)
    }

    pub(super) fn map_piece(
        &self,
        members: &[MdRaidMemberMetadata],
        slots: &[Option<usize>],
        logical: u64,
        length: u64,
    ) -> Result<MdReadStep, MdReadPlanError> {
        let chunk = logical / self.geometry.chunk_bytes;
        let within = logical % self.geometry.chunk_bytes;
        let count = (self.geometry.chunk_bytes - within)
            .min(
                self.geometry
                    .logical_size
                    .checked_sub(logical)
                    .ok_or(MdReadPlanError::InvalidRange)?,
            )
            .min(length);
        let mut copies = Vec::new();
        let mapped = self.geometry.copies(chunk).map_err(|error| match error {
            MdRaidError::SizeOverflow => MdReadPlanError::Overflow,
            _ => MdReadPlanError::InvalidMapping,
        })?;
        for (slot, copy_offset) in mapped {
            if slots.get(slot).copied().flatten().is_some() {
                let offset = copy_offset
                    .checked_add(within)
                    .ok_or(MdReadPlanError::Overflow)?;
                copies.push(read_plan::leaf(members, slots, slot, offset, count)?);
            }
        }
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
        mut logical: u64,
        output: &mut [u8],
    ) -> std::io::Result<usize> {
        let mut total = 0usize;
        while total < output.len() {
            let step = self.map_piece(metadata, slots, logical, (output.len() - total) as u64)?;
            let MdReadOperation::CompareReadableReplicas { copies, .. } = step.operation else {
                unreachable!("RAID10 mapping must select replica comparisons");
            };
            let count = step.length as usize;
            let read =
                self.read_chunk(members, slots, &copies, &mut output[total..total + count])?;
            logical += read as u64;
            total += read;
        }
        Ok(total)
    }

    fn read_chunk(
        &self,
        members: &mut [MdRaidMember],
        slots: &[Option<usize>],
        copies: &[MdReadLeaf],
        output: &mut [u8],
    ) -> std::io::Result<usize> {
        let mut last_error = None;
        let mut first_read = false;
        let mut candidate = vec![0; output.len()];
        for copy in copies {
            match read_member(
                members,
                slots,
                copy.slot as usize,
                copy.source_offset,
                &mut candidate,
            ) {
                Ok(()) if first_read && output != candidate => {
                    return Err(std::io::Error::new(
                        std::io::ErrorKind::InvalidData,
                        "RAID10 readable replicas disagree",
                    ));
                }
                Ok(()) => {
                    output.copy_from_slice(&candidate);
                    first_read = true;
                }
                Err(error) => last_error = Some(error),
            }
        }
        if first_read {
            return Ok(output.len());
        }
        Err(last_error.unwrap_or_else(|| std::io::Error::other("RAID10 has no readable copy")))
    }
}

struct Geometry {
    raid_disks: u64,
    near: u64,
    far: u64,
    offset: bool,
    far_set_size: u64,
    chunk_bytes: u64,
    stride_bytes: u64,
    logical_size: u64,
}

impl Geometry {
    fn new(
        layout: u32,
        raid_disks: u64,
        chunk_bytes: u64,
        device_bytes: u64,
    ) -> Result<Self, MdRaidError> {
        let near = u64::from(layout & 0xff);
        let far = u64::from((layout >> 8) & 0xff);
        let copies = near.checked_mul(far).ok_or(MdRaidError::SizeOverflow)?;
        if near == 0 || far == 0 || copies < 2 || copies > raid_disks {
            return Err(MdRaidError::MetadataConflict(
                "RAID10 layout has an invalid copy count".to_string(),
            ));
        }
        let far_set_size = match layout >> 17 {
            0 => raid_disks,
            1 => raid_disks / far,
            2 => near * far,
            _ => {
                return Err(MdRaidError::MetadataConflict(
                    "RAID10 layout has unsupported far-set flags".to_string(),
                ))
            }
        };
        if far_set_size == 0 || far_set_size > raid_disks {
            return Err(MdRaidError::MetadataConflict(
                "RAID10 far-set geometry is invalid".to_string(),
            ));
        }
        let chunks_per_device = device_bytes / chunk_bytes;
        let array_chunks = (chunks_per_device / far)
            .checked_mul(raid_disks)
            .and_then(|value| value.checked_div(near))
            .ok_or(MdRaidError::SizeOverflow)?;
        let used_chunks = array_chunks
            .checked_mul(copies)
            .ok_or(MdRaidError::SizeOverflow)?
            .div_ceil(raid_disks);
        let stride_chunks = if layout & (1 << 16) != 0 {
            1
        } else {
            used_chunks / far
        };
        let logical_chunks = (used_chunks / far)
            .checked_mul(raid_disks)
            .and_then(|value| value.checked_div(near))
            .ok_or(MdRaidError::SizeOverflow)?;
        Ok(Self {
            raid_disks,
            near,
            far,
            offset: layout & (1 << 16) != 0,
            far_set_size,
            chunk_bytes,
            stride_bytes: stride_chunks
                .checked_mul(chunk_bytes)
                .ok_or(MdRaidError::SizeOverflow)?,
            logical_size: logical_chunks
                .checked_mul(chunk_bytes)
                .ok_or(MdRaidError::SizeOverflow)?,
        })
    }

    fn copies(&self, chunk: u64) -> Result<Vec<(usize, u64)>, MdRaidError> {
        let scaled = chunk
            .checked_mul(self.near)
            .ok_or(MdRaidError::SizeOverflow)?;
        let mut stripe = scaled / self.raid_disks;
        let mut device = scaled % self.raid_disks;
        if self.offset {
            stripe = stripe
                .checked_mul(self.far)
                .ok_or(MdRaidError::SizeOverflow)?;
        }
        let mut base = stripe
            .checked_mul(self.chunk_bytes)
            .ok_or(MdRaidError::SizeOverflow)?;
        let last_set_start = (self.raid_disks / self.far_set_size - 1) * self.far_set_size;
        let last_set_size = self.far_set_size + self.raid_disks % self.far_set_size;
        let mut output = Vec::with_capacity((self.near * self.far) as usize);
        for near_copy in 0..self.near {
            let mut copy_device = device;
            let mut copy_offset = base;
            output.push((copy_device as usize, copy_offset));
            for _ in 1..self.far {
                let set = copy_device / self.far_set_size;
                copy_device += self.near;
                if !self.raid_disks.is_multiple_of(self.far_set_size)
                    && copy_device > last_set_start
                {
                    copy_device -= last_set_start;
                    copy_device %= last_set_size;
                    copy_device += last_set_start;
                } else {
                    copy_device %= self.far_set_size;
                    copy_device += self.far_set_size * set;
                }
                copy_offset = copy_offset
                    .checked_add(self.stride_bytes)
                    .ok_or(MdRaidError::SizeOverflow)?;
                output.push((copy_device as usize, copy_offset));
            }
            device += 1;
            if device >= self.raid_disks {
                device = 0;
                if near_copy + 1 < self.near {
                    base = base
                        .checked_add(self.chunk_bytes)
                        .ok_or(MdRaidError::SizeOverflow)?;
                }
            }
        }
        Ok(output)
    }

    fn covered_by(&self, slots: &[u64]) -> Result<bool, MdRaidError> {
        for chunk in 0..self.raid_disks {
            if !self
                .copies(chunk)?
                .iter()
                .any(|(slot, _)| slots.contains(&(*slot as u64)))
            {
                return Ok(false);
            }
        }
        Ok(true)
    }
}
