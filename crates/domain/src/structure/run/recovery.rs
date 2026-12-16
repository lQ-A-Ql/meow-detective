use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunRecoveryStage {
    Preparation,
    Publication,
}

impl RunRecoveryStage {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Preparation => "preparation",
            Self::Publication => "publication",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunRecoveryCode {
    ManifestMissing,
    ManifestInvalid,
    ManifestConflict,
    ManifestWriteUnavailable,
    ResultMissing,
    ResultInvalid,
    ResultGenerationChanged,
}

impl RunRecoveryCode {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::ManifestMissing => "manifest_missing",
            Self::ManifestInvalid => "manifest_invalid",
            Self::ManifestConflict => "manifest_conflict",
            Self::ManifestWriteUnavailable => "manifest_write_unavailable",
            Self::ResultMissing => "result_missing",
            Self::ResultInvalid => "result_invalid",
            Self::ResultGenerationChanged => "result_generation_changed",
        }
    }

    pub const fn message(self) -> &'static str {
        match self {
            Self::ManifestMissing => "The import manifest is missing; repair the evidence set and retry this run.",
            Self::ManifestInvalid => "The import manifest is invalid; repair the evidence set and retry this run.",
            Self::ManifestConflict => "The import manifest conflicts with existing evidence; repair it and retry this run.",
            Self::ManifestWriteUnavailable => "The import manifest could not be written; repair its destination and retry this run.",
            Self::ResultMissing => "A validated import result is missing; restore the result and retry publication.",
            Self::ResultInvalid => "An import result could not be verified; repair the result and retry publication.",
            Self::ResultGenerationChanged => "Evidence changed while the import result was being validated; refresh evidence and retry.",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunRecoveryFailure {
    pub stage: RunRecoveryStage,
    pub code: RunRecoveryCode,
}

impl RunRecoveryFailure {
    pub const fn message(&self) -> &'static str {
        self.code.message()
    }

    pub const fn retryable(&self) -> bool {
        true
    }
}

impl std::fmt::Display for RunRecoveryFailure {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.message())
    }
}

impl std::error::Error for RunRecoveryFailure {}
