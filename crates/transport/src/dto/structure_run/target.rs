use serde::{Deserialize, Deserializer, Serialize};

use super::{
    target_consistency,
    validation::{self, DtoResult},
    wire, StructureCoverageSummaryDto, StructureTargetStatusDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureTargetDto {
    pub target_id: String,
    pub status: StructureTargetStatusDto,
    pub coverage_json: String,
    pub coverage_summary: StructureCoverageSummaryDto,
    /// Complete fixed target EvidenceRef text derived from this attempt's actual receipts.
    pub lineage_subjects: Vec<String>,
    /// Actual receipt source revisions; these references make no Target claim.
    pub source_lineage_subjects: Vec<String>,
    pub result_json: String,
}

impl StructureTargetDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.target_id, "targetId")?;
        validation::result_json(&self.coverage_json, "coverageJson")?;
        self.coverage_summary.validate()?;
        validation::page_len(self.lineage_subjects.len())?;
        for subject in &self.lineage_subjects {
            validation::result_json(subject, "lineageSubjects")?;
            let reference: serde_json::Value = serde_json::from_str(subject)
                .map_err(|_| super::StructureRunDtoError::InvalidJson("lineageSubjects"))?;
            if reference["kind"] != "target" || reference["targetId"] != self.target_id {
                return Err(super::StructureRunDtoError::TargetResultMismatch(
                    "lineageSubjects",
                ));
            }
        }
        validation::page_len(self.source_lineage_subjects.len())?;
        for subject in &self.source_lineage_subjects {
            validation::result_json(subject, "sourceLineageSubjects")?;
            let reference: serde_json::Value = serde_json::from_str(subject)
                .map_err(|_| super::StructureRunDtoError::InvalidJson("sourceLineageSubjects"))?;
            if reference["kind"] != "source_revision" {
                return Err(super::StructureRunDtoError::TargetResultMismatch(
                    "sourceLineageSubjects",
                ));
            }
        }
        validation::result_json(&self.result_json, "resultJson")?;
        target_consistency::validate(self)
    }
}

impl<'de> Deserialize<'de> for StructureTargetDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureTargetDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            target_id: String,
            status: StructureTargetStatusDto,
            coverage_json: String,
            coverage_summary: StructureCoverageSummaryDto,
            lineage_subjects: Vec<String>,
            source_lineage_subjects: Vec<String>,
            result_json: String,
        }
        let target = Record::deserialize(deserializer)?;
        target.validate().map_err(serde::de::Error::custom)?;
        Ok(target)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureTargetPageDto {
    #[serde(deserialize_with = "wire::text")]
    pub run_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub attempt_id: String,
    #[serde(deserialize_with = "wire::text")]
    pub query_version: String,
    #[serde(deserialize_with = "wire::decimal")]
    pub event_sequence: String,
    #[serde(deserialize_with = "wire::entries")]
    pub entries: Vec<StructureTargetDto>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "wire::cursor"
    )]
    pub next_cursor: Option<String>,
}

impl StructureTargetPageDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::text(&self.query_version, "queryVersion")?;
        validation::decimal(&self.event_sequence, "eventSequence")?;
        validation::page_len(self.entries.len())?;
        for entry in &self.entries {
            entry.validate()?;
        }
        validation::cursor(self.next_cursor.as_deref())
    }
}
