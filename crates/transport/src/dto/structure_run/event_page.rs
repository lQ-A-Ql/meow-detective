use serde::{Deserialize, Deserializer, Serialize};

use super::{
    validation::{self, DtoResult},
    StructureRunDtoError, StructureRunEventDto,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureRunEventPageDto {
    pub run_id: String,
    pub attempt_id: String,
    pub query_version: String,
    pub event_sequence: String,
    pub entries: Vec<StructureRunEventDto>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next_cursor: Option<String>,
}

impl StructureRunEventPageDto {
    pub fn validate(&self) -> DtoResult {
        validation::text(&self.run_id, "runId")?;
        validation::text(&self.attempt_id, "attemptId")?;
        validation::text(&self.query_version, "queryVersion")?;
        let high_water = validation::decimal(&self.event_sequence, "eventSequence")?;
        validation::page_len(self.entries.len())?;
        validation::cursor(self.next_cursor.as_deref())?;
        let mut previous = 0;
        for event in &self.entries {
            event.validate()?;
            let sequence = validation::decimal(&event.sequence, "sequence")?;
            if event.run_id != self.run_id || sequence <= previous || sequence > high_water {
                return Err(StructureRunDtoError::InvalidEventOrder);
            }
            previous = sequence;
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureRunEventPageDto {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureRunEventPageDto",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            run_id: String,
            attempt_id: String,
            query_version: String,
            event_sequence: String,
            entries: Vec<StructureRunEventDto>,
            next_cursor: Option<String>,
        }
        let page = Record::deserialize(deserializer)?;
        page.validate().map_err(serde::de::Error::custom)?;
        Ok(page)
    }
}
