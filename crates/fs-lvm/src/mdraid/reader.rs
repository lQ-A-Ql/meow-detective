use super::{format_hex, signed_seek, MdRaidError, MdRaidMember};
use evidence_core::{EvidenceReader, ReaderInfo};
use std::io::{Read, Seek, SeekFrom};
use std::path::PathBuf;

mod layout;
mod linear;
mod parity;
mod parity_mirror;
mod raid0;
mod raid10;

pub use layout::{MdRaidLayout, MdRaidMemberMetadata};
use parity::ParityState;
pub(super) use parity::{rebuild_recovery_range, recovery_slot_role};
use parity_mirror::MirrorState;
use raid0::Raid0State;
pub use raid10::raid10_copy_slots;
use raid10::Raid10State;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RaidMemberGeometry {
    pub slot: u32,
    pub data_offset_bytes: u64,
    pub data_size_bytes: u64,
    pub events: u64,
    pub rebuilding: bool,
}

pub struct MdRaidReader {
    members: Vec<MdRaidMember>,
    pub(super) layout: MdRaidLayout,
    info: ReaderInfo,
    position: u64,
}

enum Backend {
    Linear(linear::LinearState),
    Raid0(Raid0State),
    Mirror(MirrorState),
    Parity(ParityState),
    Raid10(Raid10State),
}

impl MdRaidReader {
    pub fn open(members: Vec<MdRaidMember>) -> Result<Self, MdRaidError> {
        let layout = MdRaidLayout::new(
            members
                .iter()
                .map(|member| MdRaidMemberMetadata {
                    superblock: member.superblock.clone(),
                    reader_size: member.reader.info().size,
                })
                .collect(),
        )?;
        let first = &layout.members[0].superblock;
        let array_id = format_hex(&first.array_uuid);
        let kind = if first.level == -1 {
            "Linux MD linear".to_string()
        } else {
            format!("Linux MD RAID{}", first.level)
        };
        Ok(Self {
            info: ReaderInfo {
                path: PathBuf::from(format!("mdraid://{array_id}")),
                size: layout.logical_size(),
                kind,
            },
            members,
            layout,
            position: 0,
        })
    }

    pub fn logical_size(&self) -> u64 {
        self.layout.logical_size()
    }

    fn read_at_inner(&mut self, logical: u64, output: &mut [u8]) -> std::io::Result<usize> {
        if logical >= self.logical_size() || output.is_empty() {
            return Ok(0);
        }
        let limit = (self.logical_size() - logical).min(output.len() as u64) as usize;
        let metadata = &self.layout.members;
        let slots = &self.layout.slots;
        match &mut self.layout.backend {
            Backend::Linear(state) => state.read(
                &mut self.members,
                metadata,
                slots,
                logical,
                &mut output[..limit],
            ),
            Backend::Raid0(state) => state.read(
                &mut self.members,
                metadata,
                slots,
                logical,
                &mut output[..limit],
            ),
            Backend::Mirror(state) => state.read(
                &mut self.members,
                metadata,
                slots,
                logical,
                &mut output[..limit],
            ),
            Backend::Parity(state) => state.read(
                &mut self.members,
                metadata,
                slots,
                logical,
                &mut output[..limit],
            ),
            Backend::Raid10(state) => state.read(
                &mut self.members,
                metadata,
                slots,
                logical,
                &mut output[..limit],
            ),
        }
    }
}

impl MdRaidLayout {
    pub(super) fn read_plan_metadata(&self) -> &super::MdRaidSuperblock {
        &self.members[0].superblock
    }

    pub(super) fn map_piece(
        &self,
        logical: u64,
        length: u64,
    ) -> Result<super::read_plan::MdReadStep, super::read_plan::MdReadPlanError> {
        match &self.backend {
            Backend::Linear(state) => state.map_piece(&self.members, &self.slots, logical, length),
            Backend::Raid0(state) => state.map_piece(&self.members, &self.slots, logical, length),
            Backend::Mirror(state) => state.map_piece(&self.members, &self.slots, logical, length),
            Backend::Parity(state) => state.plan_piece(&self.members, &self.slots, logical, length),
            Backend::Raid10(state) => state.map_piece(&self.members, &self.slots, logical, length),
        }
    }
}

fn read_member(
    members: &mut [MdRaidMember],
    slot_member: &[Option<usize>],
    slot: usize,
    offset: u64,
    output: &mut [u8],
) -> std::io::Result<()> {
    let member = slot_member
        .get(slot)
        .and_then(|member| *member)
        .ok_or_else(|| std::io::Error::other(format!("MD RAID slot {slot} is missing")))?;
    let reader = &mut members[member].reader;
    reader.seek(SeekFrom::Start(offset))?;
    reader.read_exact(output)
}

impl Read for MdRaidReader {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let read = self.read_at_inner(self.position, buffer)?;
        self.position = self.position.saturating_add(read as u64);
        Ok(read)
    }
}

impl Seek for MdRaidReader {
    fn seek(&mut self, position: SeekFrom) -> std::io::Result<u64> {
        let next = match position {
            SeekFrom::Start(value) => value,
            SeekFrom::End(value) => signed_seek(self.logical_size(), value)?,
            SeekFrom::Current(value) => signed_seek(self.position, value)?,
        };
        self.position = next;
        Ok(next)
    }
}

impl EvidenceReader for MdRaidReader {
    fn read_metrics(&self) -> evidence_core::reader::EvidenceReadMetrics {
        let mut metrics = evidence_core::reader::EvidenceReadMetrics::default();
        for member in &self.members {
            metrics.merge(member.reader.read_metrics());
        }
        metrics
    }

    fn info(&self) -> &ReaderInfo {
        &self.info
    }
}
