use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureByteRangeDto {
    pub start: String,
    pub length: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureCoverageVersionDto {
    pub adapter_id: String,
    pub native_kind: String,
    /// Preserve native version JSON or text without converting its numbers in JavaScript.
    pub native_value: String,
    pub witness_sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureCoverageContextDto {
    pub view_id: String,
    pub native_namespace: String,
    pub version: StructureCoverageVersionDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureKeyBoundaryDto {
    UnboundedStart,
    Before {
        native_key_hex: String,
        sort_key_hex: String,
    },
    After {
        native_key_hex: String,
        sort_key_hex: String,
    },
    UnboundedEnd,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureKeyRangeDto {
    pub lower: StructureKeyBoundaryDto,
    pub upper: StructureKeyBoundaryDto,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureSequenceRangeDto {
    pub first: String,
    pub last_inclusive: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureCoverageClockDto {
    Utc {
        #[serde(skip_serializing_if = "Option::is_none")]
        uncertainty_nanoseconds: Option<String>,
    },
    FixedOffset {
        seconds: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        uncertainty_nanoseconds: Option<String>,
    },
    TimezoneUnknown {
        #[serde(skip_serializing_if = "Option::is_none")]
        uncertainty_nanoseconds: Option<String>,
    },
    Monotonic {
        clock_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        uncertainty_nanoseconds: Option<String>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureRuntimeComponentDto {
    Process {
        process_id: String,
    },
    MemoryRegion {
        process_id: String,
        range: StructureByteRangeDto,
    },
    NativeState {
        native_kind: String,
        native_id: String,
    },
}
