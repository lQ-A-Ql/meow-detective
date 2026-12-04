mod mapping;

use serde::{Deserialize, Deserializer, Serialize};

use crate::LvmError;

pub(crate) use mapping::plan_mapped_volume_read_budget;
pub use mapping::plan_mapped_volume_read_with_limits;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
/// A half-open byte range; an empty range at the volume end is valid.
pub struct NativeLvRange {
    pub start: u64,
    pub length: u64,
}

impl NativeLvRange {
    pub fn new(start: u64, length: u64) -> Result<Self, NativeLvReadPlanError> {
        start
            .checked_add(length)
            .ok_or(NativeLvReadPlanError::RangeOverflow)?;
        Ok(Self { start, length })
    }

    pub fn end(self) -> Result<u64, NativeLvReadPlanError> {
        self.start
            .checked_add(self.length)
            .ok_or(NativeLvReadPlanError::RangeOverflow)
    }

    pub fn validate(self, size: u64) -> Result<(), NativeLvReadPlanError> {
        if self.end()? > size {
            return Err(NativeLvReadPlanError::OutOfBounds);
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for NativeLvRange {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Record {
            start: u64,
            length: u64,
        }
        let record = Record::deserialize(deserializer)?;
        Self::new(record.start, record.length).map_err(serde::de::Error::custom)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeLvPathStep {
    pub lv_uuid: String,
    /// Coordinates local to this LV, ordered from the requested LV to the leaf.
    pub range: NativeLvRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum NativeLvReadTarget {
    PhysicalVolume {
        /// Index in the pool's PV reader order, resolved from VG metadata.
        pv_index: usize,
        pv_uuid: String,
        /// Absolute bytes in that reader, including the PV and data-area starts.
        source_range: NativeLvRange,
    },
    Zero {
        reason: NativeZeroReason,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeZeroReason {
    UnmappedThinBlock,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeLvReadSpan {
    pub logical_range: NativeLvRange,
    pub lv_path: Vec<NativeLvPathStep>,
    pub target: NativeLvReadTarget,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeThinReadWitness {
    pub pool_lv_uuid: String,
    pub metadata_lv_uuid: String,
    pub data_lv_uuid: String,
    pub transaction_id: u64,
    pub device_id: u64,
    pub data_block_size: u64,
    pub mapping_root: u64,
    pub details_root: u64,
    pub metadata_snapshot: u64,
    pub device_transaction_id: u64,
    pub mapped_blocks: u64,
    /// Actual checked metadata reads, with metadata-LV and physical-PV paths.
    pub metadata_spans: Vec<NativeLvReadSpan>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeThinReadContinuation {
    pub vg_uuid: String,
    pub vg_seqno: u64,
    pub lv_uuid: String,
    pub volume_index: usize,
    pub requested: NativeLvRange,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeThinMetadataDemand {
    pub continuation: NativeThinReadContinuation,
    pub pool_lv_uuid: String,
    pub data_lv_uuid: String,
    pub device_id: u64,
    pub expected_transaction_id: u64,
    /// The metadata device required to reopen and continue this exact request.
    pub metadata_view: NativeLvReadPlan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeLvReadPlan {
    pub vg_uuid: String,
    pub vg_seqno: u64,
    pub lv_uuid: String,
    pub requested: NativeLvRange,
    pub spans: Vec<NativeLvReadSpan>,
    /// Present only when an actual admitted thin metadata view proves the map.
    pub thin_witness: Option<NativeThinReadWitness>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NativeLvReadPlanLimits {
    /// Metadata sorting work, dependency/PV visits, chunks and path updates.
    pub max_visits: u64,
    /// Physical leaf spans, charged before allocating each output span.
    pub max_spans: usize,
}

impl NativeLvReadPlanLimits {
    pub const STANDARD: Self = Self {
        max_visits: 1_048_576,
        max_spans: 65_536,
    };

    pub fn validate(self) -> Result<(), NativeLvReadPlanError> {
        if self.max_visits == 0 || self.max_spans == 0 {
            return Err(NativeLvReadPlanError::InvalidLimits);
        }
        Ok(())
    }
}

#[derive(Debug, thiserror::Error)]
pub enum NativeLvReadPlanError {
    #[error("logical volume read range overflows")]
    RangeOverflow,
    #[error("logical volume read range exceeds the selected volume")]
    OutOfBounds,
    #[error("logical volume read plan span count {required} exceeds {limit}")]
    SpanLimit { required: u64, limit: u64 },
    #[error("logical volume mapping work {required} exceeds {limit}")]
    TraversalLimit { required: u64, limit: u64 },
    #[error("logical volume metadata read {required} bytes exceeds {limit}")]
    ReadBytesLimit { required: u64, limit: u64 },
    #[error("logical volume mapping limits must be nonzero")]
    InvalidLimits,
    #[error("thin mapping requires the actual admitted thin metadata")]
    ThinMetadataRequired,
    #[error("thin range planning requires the identified metadata device")]
    MetadataReadRequired {
        demand: Box<NativeThinMetadataDemand>,
    },
    #[error("thin metadata continuation differs from the admitted pool version")]
    ThinContinuationChanged,
    #[error("unsupported logical volume read mapping for {lv_uuid}: {feature}")]
    Unsupported { lv_uuid: String, feature: String },
    #[error(transparent)]
    Native(#[from] LvmError),
}

pub(crate) struct MappingBudget {
    visits: u64,
    spans: u64,
    limits: NativeLvReadPlanLimits,
}

impl MappingBudget {
    pub(crate) fn new(limits: NativeLvReadPlanLimits) -> Result<Self, NativeLvReadPlanError> {
        limits.validate()?;
        Ok(Self {
            visits: 0,
            spans: 0,
            limits,
        })
    }

    pub(crate) fn visit(&mut self) -> Result<(), NativeLvReadPlanError> {
        self.charge(1)
    }

    pub(crate) fn charge(&mut self, count: u64) -> Result<(), NativeLvReadPlanError> {
        self.visits = self
            .visits
            .checked_add(count)
            .ok_or(NativeLvReadPlanError::RangeOverflow)?;
        if self.visits > self.limits.max_visits {
            return Err(NativeLvReadPlanError::TraversalLimit {
                required: self.visits,
                limit: self.limits.max_visits,
            });
        }
        Ok(())
    }

    pub(crate) fn metadata_entries(&mut self, count: usize) -> Result<(), NativeLvReadPlanError> {
        let count = u64::try_from(count).map_err(|_| NativeLvReadPlanError::RangeOverflow)?;
        let levels = u64::from(u64::BITS - count.leading_zeros()).max(1);
        self.charge(
            count
                .checked_mul(levels)
                .ok_or(NativeLvReadPlanError::RangeOverflow)?,
        )
    }

    pub(crate) fn emit(&mut self) -> Result<(), NativeLvReadPlanError> {
        self.visit()?;
        self.spans = self
            .spans
            .checked_add(1)
            .ok_or(NativeLvReadPlanError::RangeOverflow)?;
        if self.spans > self.limits.max_spans as u64 {
            return Err(NativeLvReadPlanError::SpanLimit {
                required: self.spans,
                limit: self.limits.max_spans as u64,
            });
        }
        Ok(())
    }
}

pub(super) fn native_error(error: LvmError, lv_uuid: &str) -> NativeLvReadPlanError {
    match error {
        LvmError::UnsupportedSegment { seg_type, .. } => NativeLvReadPlanError::Unsupported {
            lv_uuid: lv_uuid.into(),
            feature: seg_type,
        },
        LvmError::UnsupportedThinSnapshotOrigin {
            origin_kind,
            origin,
            ..
        } => NativeLvReadPlanError::Unsupported {
            lv_uuid: lv_uuid.into(),
            feature: format!("{origin_kind}: {origin}"),
        },
        error => NativeLvReadPlanError::Native(error),
    }
}
