use serde::{Deserialize, Serialize};

use super::{
    validation::{self, DtoResult},
    wire,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum StructureRunScopeDto {
    Run {},
    Targets {
        #[serde(deserialize_with = "wire::target_ids")]
        target_ids: Vec<String>,
    },
}

impl StructureRunScopeDto {
    pub fn validate(&self) -> DtoResult {
        match self {
            Self::Run {} => Ok(()),
            Self::Targets { target_ids } => validation::target_ids(target_ids),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunCancelRequestDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    pub scope: StructureRunScopeDto,
}

impl StructureRunCancelRequestDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        self.scope.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunRetryRequestDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    pub scope: StructureRunScopeDto,
    #[serde(deserialize_with = "wire::text")]
    pub client_request_key: String,
}

impl StructureRunRetryRequestDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.client_request_key, "clientRequestKey")?;
        self.scope.validate()
    }
}
