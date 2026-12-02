use super::{read_member, MdRaidMember};
use crate::mdraid::read_plan::{
    self, MdHelperRole, MdParityParameters, MdReadHelper, MdReadOperation, MdReadPlanError,
    MdReadStep, MdRecoveryAlgorithm, MdRecoveryPlan, MD_READ_PLAN_VERSION,
};
use crate::mdraid::recovery::{NativeRecoveryBranch, NativeRecoverySelection};

mod reconstruct;

pub(in crate::mdraid) fn recovery_slot_role(
    parameters: &MdParityParameters,
    slot: u32,
) -> Option<MdHelperRole> {
    if slot == parameters.p_slot {
        return Some(MdHelperRole::P);
    }
    if Some(slot) == parameters.q_slot {
        return Some(MdHelperRole::Q);
    }
    (0..parameters.data_disks).find_map(|position| {
        let placement = parity_placement(
            parameters.level,
            parameters.layout,
            parameters.raid_disks as usize,
            parameters.row,
            position as usize,
        );
        (placement.column == slot as usize).then_some(MdHelperRole::Data {
            position,
            q_exponent: placement.q_exponent as u32,
        })
    })
}

pub(in crate::mdraid) fn rebuild_recovery_range(
    parameters: &MdParityParameters,
    columns: &[Option<Vec<u8>>],
    output: &mut [u8],
) -> std::io::Result<Option<NativeRecoverySelection>> {
    let target = (0..parameters.data_disks)
        .map(|position| {
            parity_placement(
                parameters.level,
                parameters.layout,
                parameters.raid_disks as usize,
                parameters.row,
                position as usize,
            )
        })
        .find(|placement| placement.column == parameters.target_slot as usize)
        .ok_or(MdReadPlanError::InvalidMapping)?;
    if target.p != parameters.p_slot as usize
        || target.q != parameters.q_slot.map(|slot| slot as usize)
        || target.q_exponent != parameters.target_q_exponent as usize
    {
        return Err(MdReadPlanError::InvalidMapping.into());
    }
    if let Some(bytes) = &columns[target.column] {
        output.copy_from_slice(bytes);
        return Ok(Some(NativeRecoverySelection {
            branch: NativeRecoveryBranch::Direct,
            helper_slots: vec![parameters.target_slot],
        }));
    }
    reconstruct::rebuild(
        parameters.level,
        parameters.layout,
        parameters.raid_disks as usize,
        parameters.data_disks as usize,
        parameters.row,
        target,
        columns,
        output,
    )
}

pub(super) struct ParityState {
    level: i32,
    layout: u32,
    raid_disks: usize,
    data_disks: usize,
    chunk_bytes: u64,
    size: u64,
}

struct ParityPiece {
    logical: u64,
    length: u64,
    row: u64,
    within: u64,
    relative_offset: u64,
    placement: Placement,
}

impl ParityState {
    pub(super) fn new(
        level: i32,
        layout: u32,
        raid_disks: usize,
        data_disks: usize,
        chunk_bytes: u64,
        size: u64,
    ) -> Self {
        Self {
            level,
            layout,
            raid_disks,
            data_disks,
            chunk_bytes,
            size,
        }
    }

    fn map_piece(&self, logical: u64, length: u64) -> Result<ParityPiece, MdReadPlanError> {
        let chunk = logical / self.chunk_bytes;
        let within = logical % self.chunk_bytes;
        let row = chunk / self.data_disks as u64;
        let position = (chunk % self.data_disks as u64) as usize;
        let placement = parity_placement(self.level, self.layout, self.raid_disks, row, position);
        let count = (self.chunk_bytes - within)
            .min(
                self.size
                    .checked_sub(logical)
                    .ok_or(MdReadPlanError::InvalidRange)?,
            )
            .min(length);
        let relative_offset = row
            .checked_mul(self.chunk_bytes)
            .and_then(|offset| offset.checked_add(within))
            .ok_or(MdReadPlanError::Overflow)?;
        Ok(ParityPiece {
            logical,
            length: count,
            row,
            within,
            relative_offset,
            placement,
        })
    }

    pub(super) fn plan_piece(
        &self,
        members: &[MdRaidMember],
        slots: &[Option<usize>],
        logical: u64,
        length: u64,
    ) -> Result<MdReadStep, MdReadPlanError> {
        let piece = self.map_piece(logical, length)?;
        let target = slots
            .get(piece.placement.column)
            .copied()
            .flatten()
            .map(|_| {
                read_plan::leaf(
                    members,
                    slots,
                    piece.placement.column,
                    piece.relative_offset,
                    piece.length,
                )
            })
            .transpose()?;
        let roles = self.helper_roles(piece.row, piece.placement)?;
        let mut helpers = Vec::new();
        for (slot, member) in slots.iter().enumerate() {
            if member.is_some() {
                helpers.push(MdReadHelper {
                    input: read_plan::leaf(
                        members,
                        slots,
                        slot,
                        piece.relative_offset,
                        piece.length,
                    )?,
                    role: roles
                        .get(slot)
                        .cloned()
                        .flatten()
                        .ok_or(MdReadPlanError::InvalidMapping)?,
                });
            }
        }
        let recovery = MdRecoveryPlan {
            algorithm: if self.level == 6 {
                MdRecoveryAlgorithm::Raid6Pq
            } else {
                MdRecoveryAlgorithm::Xor
            },
            algorithm_version: MD_READ_PLAN_VERSION,
            parameters: MdParityParameters {
                level: self.level,
                layout: self.layout,
                raid_disks: self.raid_disks as u32,
                data_disks: self.data_disks as u32,
                chunk_bytes: self.chunk_bytes,
                row: piece.row,
                within_chunk: piece.within,
                p_slot: piece.placement.p as u32,
                q_slot: piece.placement.q.map(|q| q as u32),
                target_slot: piece.placement.column as u32,
                target_q_exponent: piece.placement.q_exponent as u32,
            },
            missing_slots: slots
                .iter()
                .enumerate()
                .filter_map(|(slot, member)| member.is_none().then_some(slot as u32))
                .collect(),
            helpers,
        };
        Ok(MdReadStep {
            logical_start: piece.logical,
            length: piece.length,
            operation: MdReadOperation::Parity { target, recovery },
        })
    }

    fn helper_roles(
        &self,
        row: u64,
        target: Placement,
    ) -> Result<Vec<Option<MdHelperRole>>, MdReadPlanError> {
        let mut roles = vec![None; self.raid_disks];
        *roles
            .get_mut(target.p)
            .ok_or(MdReadPlanError::InvalidMapping)? = Some(MdHelperRole::P);
        if let Some(q) = target.q {
            *roles.get_mut(q).ok_or(MdReadPlanError::InvalidMapping)? = Some(MdHelperRole::Q);
        }
        for position in 0..self.data_disks {
            let placement =
                parity_placement(self.level, self.layout, self.raid_disks, row, position);
            let role = roles
                .get_mut(placement.column)
                .ok_or(MdReadPlanError::InvalidMapping)?;
            if role
                .replace(MdHelperRole::Data {
                    position: position as u32,
                    q_exponent: placement.q_exponent as u32,
                })
                .is_some()
            {
                return Err(MdReadPlanError::InvalidMapping);
            }
        }
        Ok(roles)
    }

    pub(super) fn read(
        &mut self,
        members: &mut [MdRaidMember],
        slots: &[Option<usize>],
        mut logical: u64,
        output: &mut [u8],
    ) -> std::io::Result<usize> {
        let mut total = 0usize;
        while total < output.len() {
            let piece = self.map_piece(logical, (output.len() - total) as u64)?;
            let count = piece.length as usize;
            let destination = &mut output[total..total + count];
            if !self.read_or_rebuild(members, slots, &piece, destination)? {
                return Err(std::io::Error::other("RAID parity reconstruction failed"));
            }
            logical += count as u64;
            total += count;
        }
        Ok(total)
    }

    fn read_or_rebuild(
        &self,
        members: &mut [MdRaidMember],
        slots: &[Option<usize>],
        piece: &ParityPiece,
        output: &mut [u8],
    ) -> std::io::Result<bool> {
        if self
            .read_column(
                members,
                slots,
                piece.relative_offset,
                piece.placement.column,
                output,
            )
            .is_ok()
        {
            return Ok(true);
        }
        let missing = slots
            .iter()
            .enumerate()
            .filter_map(|(slot, member)| member.is_none().then_some(slot))
            .collect::<Vec<_>>();
        if missing.len() > usize::from(self.level == 6) + 1 {
            return Ok(false);
        }
        let columns = (0..self.raid_disks)
            .map(|column| {
                self.read_column_buffer(members, slots, piece.relative_offset, column, output.len())
                    .ok()
            })
            .collect::<Vec<_>>();
        reconstruct::rebuild(
            self.level,
            self.layout,
            self.raid_disks,
            self.data_disks,
            piece.row,
            piece.placement,
            &columns,
            output,
        )
        .map(|selection| selection.is_some())
    }

    fn read_column_buffer(
        &self,
        members: &mut [MdRaidMember],
        slots: &[Option<usize>],
        relative_offset: u64,
        column: usize,
        count: usize,
    ) -> std::io::Result<Vec<u8>> {
        let mut output = vec![0u8; count];
        self.read_column(members, slots, relative_offset, column, &mut output)?;
        Ok(output)
    }

    fn read_column(
        &self,
        members: &mut [MdRaidMember],
        slots: &[Option<usize>],
        relative_offset: u64,
        column: usize,
        output: &mut [u8],
    ) -> std::io::Result<()> {
        let input = read_plan::leaf(members, slots, column, relative_offset, output.len() as u64)?;
        read_member(members, slots, column, input.source_offset, output)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Placement {
    pub(super) p: usize,
    pub(super) q: Option<usize>,
    pub(super) column: usize,
    pub(super) q_exponent: usize,
}

pub(super) fn parity_placement(
    level: i32,
    layout: u32,
    n: usize,
    row: u64,
    position: usize,
) -> Placement {
    if level == 4 {
        return Placement {
            p: n - 1,
            q: None,
            column: position,
            q_exponent: position,
        };
    }
    if level == 5 {
        let (p, column) = match layout {
            0 => {
                let p = (n - 1) - row as usize % n;
                (
                    p,
                    if position >= p {
                        position + 1
                    } else {
                        position
                    },
                )
            }
            1 => {
                let p = row as usize % n;
                (
                    p,
                    if position >= p {
                        position + 1
                    } else {
                        position
                    },
                )
            }
            2 => {
                let p = (n - 1) - row as usize % n;
                (p, (p + 1 + position) % n)
            }
            3 => {
                let p = row as usize % n;
                (p, (p + 1 + position) % n)
            }
            4 => (0, position + 1),
            _ => (n - 1, position),
        };
        return Placement {
            p,
            q: None,
            column,
            q_exponent: position,
        };
    }
    raid6_placement(layout, n, row, position)
}

fn raid6_placement(layout: u32, n: usize, row: u64, position: usize) -> Placement {
    let data_disks = n - 2;
    let asymmetric = |p: usize| {
        if p == n - 1 {
            (p, 0, position + 1, position)
        } else {
            let column = if position >= p {
                position + 2
            } else {
                position
            };
            (p, p + 1, column, position)
        }
    };
    let (p, q, column, q_exponent) = match layout {
        0 => {
            let value = asymmetric((n - 1) - row as usize % n);
            (value.0, value.1, value.2, value.3)
        }
        1 => {
            let value = asymmetric(row as usize % n);
            (value.0, value.1, value.2, value.3)
        }
        2 => {
            let p = (n - 1) - row as usize % n;
            (p, (p + 1) % n, (p + 2 + position) % n, position)
        }
        3 => {
            let p = row as usize % n;
            (p, (p + 1) % n, (p + 2 + position) % n, position)
        }
        4 => (0, 1, position + 2, position),
        5 => (data_disks, data_disks + 1, position, position),
        8 => {
            let value = asymmetric(row as usize % n);
            (
                value.0,
                value.1,
                value.2,
                column_data_index(value.2, value.0, value.1),
            )
        }
        9 => {
            let p = (n - 1) - ((row + 1) as usize % n);
            let value = asymmetric(p);
            (
                value.0,
                value.1,
                value.2,
                column_data_index(value.2, value.0, value.1),
            )
        }
        10 => {
            let p = (n - 1) - row as usize % n;
            let q = (p + n - 1) % n;
            let column = (p + 1 + position) % n;
            (p, q, column, column_data_index(column, p, q))
        }
        16..=20 => {
            let mapped = parity_placement(5, layout - 16, n - 1, row, position);
            (mapped.p, n - 1, mapped.column, position)
        }
        _ => (data_disks, data_disks + 1, position, position),
    };
    Placement {
        p,
        q: Some(q),
        column,
        q_exponent,
    }
}

fn column_data_index(column: usize, p: usize, q: usize) -> usize {
    (0..column)
        .filter(|candidate| *candidate != p && *candidate != q)
        .count()
}
