use super::error::spool_error;
use super::RecoverySpoolError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpoolSourceKind {
    Sst,
    Wal,
}

impl SpoolSourceKind {
    /// Stable source-kind byte used by canonical recovery digests.
    pub fn encoded(self) -> u8 {
        match self {
            Self::Sst => 0,
            Self::Wal => 1,
        }
    }

    pub(super) fn decode(value: u8) -> Result<Self, RecoverySpoolError> {
        match value {
            0 => Ok(Self::Sst),
            1 => Ok(Self::Wal),
            _ => Err(spool_error("stored mutation has an invalid source kind")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SpoolProvenance {
    pub source_kind: SpoolSourceKind,
    pub file_number: u64,
    pub level: Option<u32>,
    pub physical_offset: u64,
    pub primary_ordinal: u64,
    pub secondary_ordinal: u64,
}

pub struct SpoolPointInput<'a> {
    pub column_family_id: u32,
    pub user_key: &'a [u8],
    pub sequence: u64,
    pub value_type: u8,
    pub value: &'a [u8],
    pub provenance: SpoolProvenance,
}

#[derive(Debug, Clone, Copy)]
pub struct SpoolPointRef<'a> {
    pub column_family_id: u32,
    pub user_key: &'a [u8],
    pub sequence: u64,
    pub value_type: u8,
    pub value: &'a [u8],
    pub provenance: SpoolProvenance,
}

pub struct SpoolRangeInput<'a> {
    pub column_family_id: u32,
    pub start_key: &'a [u8],
    pub end_key: &'a [u8],
    pub sequence: u64,
    pub provenance: SpoolProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpoolPoint {
    pub column_family_id: u32,
    pub user_key: Vec<u8>,
    pub sequence: u64,
    pub value_type: u8,
    pub value: Vec<u8>,
    pub provenance: SpoolProvenance,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SpoolRange {
    pub column_family_id: u32,
    pub start_key: Vec<u8>,
    pub end_key: Vec<u8>,
    pub sequence: u64,
    pub provenance: SpoolProvenance,
}
