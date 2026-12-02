use serde::{Deserialize, Serialize};

use super::{StructureByteRangeDto, StructureCoverageVersionDto};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureCoverageSelectorDto {
    Block {
        view_id: String,
        range: StructureByteRangeDto,
    },
    File {
        view_id: String,
        namespace_snapshot: String,
        file_entry_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        stream: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        range: Option<StructureByteRangeDto>,
    },
    Object {
        view_id: String,
        native_namespace: String,
        object_id: String,
        object_version: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        range: Option<StructureByteRangeDto>,
    },
    Key {
        view_id: String,
        native_namespace: String,
        range: StructureTargetKeyRangeDto,
        boundary: StructureCoverageVersionDto,
    },
    Namespace {
        view_id: String,
        namespace_snapshot: String,
        root_id: String,
        query_json: String,
    },
    Event {
        view_id: String,
        sequence_domain: String,
        boundary: StructureCoverageVersionDto,
        #[serde(skip_serializing_if = "Option::is_none")]
        first: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        last_inclusive: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        time_json: Option<String>,
        ordering: String,
    },
    Runtime {
        view_id: String,
        snapshot_id: String,
        state_kind: String,
        scope: StructureRuntimeScopeDto,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureRuntimeScopeDto {
    Snapshot,
    Process {
        process_id: String,
    },
    Region {
        #[serde(skip_serializing_if = "Option::is_none")]
        process_id: Option<String>,
        region_id: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        range: Option<StructureByteRangeDto>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureTargetKeyRangeDto {
    All,
    Exact {
        key_hex: String,
    },
    Interval {
        #[serde(skip_serializing_if = "Option::is_none")]
        lower_key_hex: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        lower_inclusive: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        upper_key_hex: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        upper_inclusive: Option<bool>,
        ordering: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        comparator_id: Option<String>,
    },
}
