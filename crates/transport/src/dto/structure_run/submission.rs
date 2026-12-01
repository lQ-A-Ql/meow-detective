use serde::{Deserialize, Serialize};

use super::{
    validation::{self, DtoResult, MAX_STRUCTURE_RUN_SUBMISSION_BYTES},
    wire, StructureRunStateDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunSubmissionDto {
    /// Complete StructureSubmission JSON. The service validates its domain schema.
    #[serde(deserialize_with = "wire::submission_json")]
    pub submission_json: String,
    #[serde(deserialize_with = "wire::text")]
    pub client_request_key: String,
}

impl StructureRunSubmissionDto {
    pub fn validate(&self) -> DtoResult {
        validation::json_object(
            &self.submission_json,
            "submissionJson",
            MAX_STRUCTURE_RUN_SUBMISSION_BYTES,
        )?;
        validation::text(&self.client_request_key, "clientRequestKey")
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunSubmissionResultDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    pub state: StructureRunStateDto,
}

impl StructureRunSubmissionResultDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")
    }
}
