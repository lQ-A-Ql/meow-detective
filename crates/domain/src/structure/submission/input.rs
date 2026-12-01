use serde::{Deserialize, Deserializer, Serialize};

use super::StructureSubmissionError;
use crate::structure::{canonical_identity, AcquisitionId, SourceCaptureRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureIntakeRef {
    pub case_id: String,
    pub ticket_id: String,
    pub source_id: String,
    pub acquisition_id: AcquisitionId,
}

impl StructureIntakeRef {
    pub fn validate(&self) -> Result<(), StructureSubmissionError> {
        for value in [
            self.case_id.as_str(),
            self.ticket_id.as_str(),
            self.source_id.as_str(),
            self.acquisition_id.as_str(),
        ] {
            if value.trim().is_empty() || value.len() > 1024 || value.chars().any(char::is_control)
            {
                return Err(StructureSubmissionError::Input);
            }
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureIntakeRef {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", deny_unknown_fields)]
        struct Record {
            case_id: String,
            ticket_id: String,
            source_id: String,
            acquisition_id: AcquisitionId,
        }
        let record = Record::deserialize(deserializer)?;
        let intake = Self {
            case_id: record.case_id,
            ticket_id: record.ticket_id,
            source_id: record.source_id,
            acquisition_id: record.acquisition_id,
        };
        intake.validate().map_err(serde::de::Error::custom)?;
        Ok(intake)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum StructureInputRef {
    Registered { capture: SourceCaptureRef },
    Intake { intake: StructureIntakeRef },
}

impl StructureInputRef {
    pub fn case_id(&self) -> &str {
        match self {
            Self::Registered { capture } => &capture.source.case_id,
            Self::Intake { intake } => &intake.case_id,
        }
    }

    pub fn source_id(&self) -> &str {
        match self {
            Self::Registered { capture } => &capture.source.source_id,
            Self::Intake { intake } => &intake.source_id,
        }
    }

    pub fn validate(&self) -> Result<(), StructureSubmissionError> {
        match self {
            Self::Registered { capture } => capture
                .validate()
                .map_err(|_| StructureSubmissionError::Input),
            Self::Intake { intake } => intake.validate(),
        }
    }

    pub fn identity(&self) -> Result<String, StructureSubmissionError> {
        self.validate()?;
        Ok(canonical_identity("structure-input-v1", self)?)
    }
}
