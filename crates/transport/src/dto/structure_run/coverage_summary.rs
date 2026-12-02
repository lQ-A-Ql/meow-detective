mod ranges;
mod selector;
mod validation;

use serde::{Deserialize, Deserializer, Serialize};

pub use ranges::{
    StructureByteRangeDto, StructureCoverageClockDto, StructureCoverageContextDto,
    StructureCoverageVersionDto, StructureKeyBoundaryDto, StructureKeyRangeDto,
    StructureRuntimeComponentDto, StructureSequenceRangeDto,
};
pub use selector::{
    StructureCoverageSelectorDto, StructureRuntimeScopeDto, StructureTargetKeyRangeDto,
};

use super::validation::DtoResult;

/// A display projection of the validated domain coverage retained in the target result.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureCoverageSummaryDto {
    pub complete: bool,
    pub has_proven_portion: bool,
    pub coverage: StructureCoverageDetailsDto,
}

impl StructureCoverageSummaryDto {
    pub fn validate(&self) -> DtoResult {
        validation::validate(self)
    }
}

impl<'de> Deserialize<'de> for StructureCoverageSummaryDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureCoverageSummaryDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            complete: bool,
            has_proven_portion: bool,
            coverage: StructureCoverageDetailsDto,
        }
        let value = Record::deserialize(deserializer)?;
        value.validate().map_err(serde::de::Error::custom)?;
        Ok(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "space",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureCoverageDetailsDto {
    Bytes {
        target_size: String,
        requested_bytes: String,
        verified_bytes: String,
        native_hole_bytes: String,
        unknown_bytes: String,
        unreadable_bytes: String,
        requested: Vec<StructureByteRangeDto>,
        verified: Vec<StructureByteRangeDto>,
        native_holes: Vec<StructureByteRangeDto>,
        unknown: Vec<StructureByteRangeDto>,
        unreadable: Vec<StructureByteRangeDto>,
    },
    Namespace {
        context: StructureCoverageContextDto,
        root_id: String,
        query_sha256: String,
        ordering_id: String,
        verified_objects: String,
        verified_pages: String,
        observed_pages: String,
        verified_eof: bool,
        #[serde(skip_serializing_if = "Option::is_none")]
        eof_witness_sha256: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        next_cursor: Option<String>,
    },
    Keys {
        context: StructureCoverageContextDto,
        comparator_id: String,
        sort_key_encoding_id: String,
        ordering_witness_sha256: String,
        requested: Vec<StructureKeyRangeDto>,
        verified: Vec<StructureKeyRangeDto>,
        tombstones: Vec<StructureKeyRangeDto>,
        unknown: Vec<StructureKeyRangeDto>,
        unreadable: Vec<StructureKeyRangeDto>,
    },
    Events {
        context: StructureCoverageContextDto,
        sequence_domain: String,
        native_ordering_id: String,
        ordering: String,
        requested: Vec<StructureSequenceRangeDto>,
        verified: Vec<StructureSequenceRangeDto>,
        native_gaps: Vec<StructureSequenceRangeDto>,
        unknown: Vec<StructureSequenceRangeDto>,
        unreadable: Vec<StructureSequenceRangeDto>,
        #[serde(skip_serializing_if = "Option::is_none")]
        event_clock: Option<StructureCoverageClockDto>,
        #[serde(skip_serializing_if = "Option::is_none")]
        observation_clock: Option<StructureCoverageClockDto>,
        #[serde(skip_serializing_if = "Option::is_none")]
        receipt_clock: Option<StructureCoverageClockDto>,
    },
    Runtime {
        context: StructureCoverageContextDto,
        snapshot_id: String,
        requested_components: String,
        captured_components: String,
        not_captured_components: String,
        unavailable_components: String,
        unknown_components: String,
        requested: Vec<StructureRuntimeComponentDto>,
        captured: Vec<StructureRuntimeComponentDto>,
        not_captured: Vec<StructureRuntimeComponentDto>,
        unavailable: Vec<StructureRuntimeComponentDto>,
        unknown: Vec<StructureRuntimeComponentDto>,
    },
    Unresolved {
        selector: StructureCoverageSelectorDto,
        selector_json: String,
    },
}
