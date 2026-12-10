use serde::{Deserialize, Serialize};

use super::{MdRaidLayout, MdRaidMemberMetadata, MdRaidMetadataVersion, MdRaidReader, SECTOR_SIZE};

pub const MD_READ_PLAN_VERSION: u32 = 1;
pub const MAX_MD_READ_PLAN_STEPS: usize = 4096;
pub const MAX_MD_READ_PLAN_INPUTS: usize = 16_384;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdReadPlan {
    pub version: u32,
    pub array_uuid: [u8; 16],
    pub metadata_version: MdRaidMetadataVersion,
    pub events: u64,
    pub level: i32,
    pub layout: u32,
    pub raid_disks: u32,
    pub chunk_bytes: u64,
    pub logical_size: u64,
    pub logical_start: u64,
    pub length: u64,
    pub steps: Vec<MdReadStep>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdReadStep {
    pub logical_start: u64,
    pub length: u64,
    pub operation: MdReadOperation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MdReadOperation {
    Direct {
        input: MdReadLeaf,
    },
    CompareReadableReplicas {
        /// First admitted copy in native order; all readable copies are compared.
        preferred_slot: u32,
        copies: Vec<MdReadLeaf>,
    },
    Parity {
        /// Direct target when present; recovery is attempted if its read fails.
        target: Option<MdReadLeaf>,
        recovery: MdRecoveryPlan,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdReadLeaf {
    pub slot: u32,
    pub device_uuid: [u8; 16],
    /// Absolute byte position in the admitted member reader's address space.
    pub source_offset: u64,
    pub length: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdRecoveryPlan {
    pub algorithm: MdRecoveryAlgorithm,
    pub algorithm_version: u32,
    pub parameters: MdParityParameters,
    pub missing_slots: Vec<u32>,
    /// Conditional native read attempts; successful I/O requires an execution trace.
    pub helpers: Vec<MdReadHelper>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MdRecoveryAlgorithm {
    Xor,
    Raid6Pq,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdParityParameters {
    pub level: i32,
    pub layout: u32,
    pub raid_disks: u32,
    pub data_disks: u32,
    pub chunk_bytes: u64,
    pub row: u64,
    pub within_chunk: u64,
    pub p_slot: u32,
    pub q_slot: Option<u32>,
    pub target_slot: u32,
    pub target_q_exponent: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MdReadHelper {
    pub input: MdReadLeaf,
    pub role: MdHelperRole,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum MdHelperRole {
    Data { position: u32, q_exponent: u32 },
    P,
    Q,
}

#[derive(Debug, thiserror::Error)]
pub enum MdReadPlanError {
    #[error("MD read plan range exceeds the logical view")]
    InvalidRange,
    #[error("MD read plan mapping arithmetic overflows")]
    Overflow,
    #[error("MD read plan requires unavailable member slot {0}")]
    MissingMember(u32),
    #[error("MD read plan mapping is inconsistent with admitted metadata")]
    InvalidMapping,
    #[error("MD read plan step count {required} exceeds {limit}")]
    StepLimit { required: usize, limit: usize },
    #[error("MD read plan input count {required} exceeds {limit}")]
    InputLimit { required: usize, limit: usize },
    #[error("MD read plan feature is unsupported: {0}")]
    Unsupported(&'static str),
}

impl From<MdReadPlanError> for std::io::Error {
    fn from(error: MdReadPlanError) -> Self {
        let kind = match error {
            MdReadPlanError::Unsupported(_) => std::io::ErrorKind::Unsupported,
            MdReadPlanError::StepLimit { .. } | MdReadPlanError::InputLimit { .. } => {
                std::io::ErrorKind::OutOfMemory
            }
            _ => std::io::ErrorKind::InvalidData,
        };
        Self::new(kind, error)
    }
}

impl MdRaidReader {
    pub fn plan_range(&self, logical: u64, length: u64) -> Result<MdReadPlan, MdReadPlanError> {
        self.layout.plan_range(logical, length)
    }
}

impl MdRaidLayout {
    /// Plans admitted metadata without reading members or changing the reader position.
    pub fn plan_range(&self, logical: u64, length: u64) -> Result<MdReadPlan, MdReadPlanError> {
        let end = logical
            .checked_add(length)
            .ok_or(MdReadPlanError::Overflow)?;
        if end > self.logical_size() || logical > self.logical_size() {
            return Err(MdReadPlanError::InvalidRange);
        }
        let metadata = self.read_plan_metadata();
        let mut steps = Vec::new();
        let mut position = logical;
        let mut inputs = 0usize;
        while position < end {
            if steps.len() >= MAX_MD_READ_PLAN_STEPS {
                return Err(MdReadPlanError::StepLimit {
                    required: steps.len() + 1,
                    limit: MAX_MD_READ_PLAN_STEPS,
                });
            }
            let step = self.map_piece(position, end - position)?;
            if step.logical_start != position || step.length == 0 || step.length > end - position {
                return Err(MdReadPlanError::InvalidMapping);
            }
            let count = match &step.operation {
                MdReadOperation::Direct { .. } => 1,
                MdReadOperation::CompareReadableReplicas { copies, .. } => copies.len(),
                MdReadOperation::Parity { target, recovery } => {
                    usize::from(target.is_some()) + recovery.helpers.len()
                }
            };
            inputs = inputs.checked_add(count).ok_or(MdReadPlanError::Overflow)?;
            if inputs > MAX_MD_READ_PLAN_INPUTS {
                return Err(MdReadPlanError::InputLimit {
                    required: inputs,
                    limit: MAX_MD_READ_PLAN_INPUTS,
                });
            }
            position = position
                .checked_add(step.length)
                .ok_or(MdReadPlanError::Overflow)?;
            steps.push(step);
        }
        Ok(MdReadPlan {
            version: MD_READ_PLAN_VERSION,
            array_uuid: metadata.array_uuid,
            metadata_version: metadata.metadata_version,
            events: metadata.events,
            level: metadata.level,
            layout: metadata.layout,
            raid_disks: metadata.raid_disks,
            chunk_bytes: u64::from(metadata.chunk_sectors) * SECTOR_SIZE,
            logical_size: self.logical_size(),
            logical_start: logical,
            length,
            steps,
        })
    }
}

pub(super) fn leaf(
    members: &[MdRaidMemberMetadata],
    slots: &[Option<usize>],
    slot: usize,
    relative_offset: u64,
    length: u64,
) -> Result<MdReadLeaf, MdReadPlanError> {
    let index = slots
        .get(slot)
        .copied()
        .flatten()
        .ok_or(MdReadPlanError::MissingMember(slot as u32))?;
    let member = members.get(index).ok_or(MdReadPlanError::InvalidMapping)?;
    let metadata = &member.superblock;
    let start = metadata
        .data_offset_sectors
        .checked_mul(SECTOR_SIZE)
        .ok_or(MdReadPlanError::Overflow)?;
    let size = metadata
        .data_size_sectors
        .checked_mul(SECTOR_SIZE)
        .ok_or(MdReadPlanError::Overflow)?;
    let source_offset = start
        .checked_add(relative_offset)
        .ok_or(MdReadPlanError::Overflow)?;
    let end = source_offset
        .checked_add(length)
        .ok_or(MdReadPlanError::Overflow)?;
    if length == 0
        || relative_offset
            .checked_add(length)
            .is_none_or(|end| end > size)
        || end > member.reader_size
    {
        return Err(MdReadPlanError::InvalidRange);
    }
    Ok(MdReadLeaf {
        slot: slot as u32,
        device_uuid: metadata.device_uuid,
        source_offset,
        length,
    })
}
