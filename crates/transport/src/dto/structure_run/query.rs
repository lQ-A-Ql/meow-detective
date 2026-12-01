use serde::{Deserialize, Serialize};

use super::{
    validation::{self, DtoResult},
    wire,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunRequestDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
}

impl StructureRunRequestDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunPageRequestDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    /// Opaque token; case, run, query version and filter binding is service-owned.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::cursor"
    )]
    pub cursor: Option<String>,
    #[serde(deserialize_with = "wire::limit")]
    pub limit: u16,
    #[serde(deserialize_with = "wire::page_bytes")]
    pub page_bytes: u32,
}

impl StructureRunPageRequestDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::cursor(self.cursor.as_deref())?;
        validation::limit(self.limit)?;
        validation::page_bytes(self.page_bytes)
    }
}
