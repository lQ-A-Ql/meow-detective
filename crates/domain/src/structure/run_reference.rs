use serde::{Deserialize, Serialize};

use super::{RunState, StructureRunError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RunReference {
    pub case_id: String,
    pub run_id: String,
    pub attempt_id: String,
    pub state: RunState,
}

impl RunReference {
    pub fn validate(&self) -> Result<(), StructureRunError> {
        super::run::validate_label(&self.case_id, "case_id")?;
        super::run::validate_label(&self.run_id, "run_id")?;
        super::run::validate_label(&self.attempt_id, "attempt_id")
    }
}
