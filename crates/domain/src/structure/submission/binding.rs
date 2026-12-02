use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};

use super::{StructureInputRef, StructureSubmission, StructureSubmissionError};
use crate::structure::{SourceCaptureRef, StructureRequest};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct InputCaptureBinding {
    pub ticket_id: String,
    pub capture: SourceCaptureRef,
}

impl StructureSubmission {
    pub fn bind_captures(
        &self,
        bindings: &[InputCaptureBinding],
    ) -> Result<StructureRequest, StructureSubmissionError> {
        self.validate()?;
        if bindings.len() > 1024 {
            return Err(StructureSubmissionError::Binding);
        }
        let mut by_ticket = BTreeMap::new();
        for binding in bindings {
            binding
                .capture
                .validate()
                .map_err(|_| StructureSubmissionError::Binding)?;
            if by_ticket
                .insert(binding.ticket_id.as_str(), &binding.capture)
                .is_some()
            {
                return Err(StructureSubmissionError::Binding);
            }
        }
        let mut used = BTreeSet::new();
        let mut captures = BTreeMap::new();
        for input in &self.inputs {
            let capture = match input {
                StructureInputRef::Registered { capture } => capture,
                StructureInputRef::Intake { intake } => {
                    let capture = by_ticket
                        .get(intake.ticket_id.as_str())
                        .ok_or(StructureSubmissionError::Binding)?;
                    if capture.source.case_id != intake.case_id
                        || capture.source.source_id != intake.source_id
                        || capture.acquisition_id != intake.acquisition_id
                    {
                        return Err(StructureSubmissionError::Binding);
                    }
                    used.insert(intake.ticket_id.as_str());
                    capture
                }
            };
            captures.insert(input.source_id(), capture.clone());
        }
        if used.len() != by_ticket.len() {
            return Err(StructureSubmissionError::Binding);
        }
        let request = StructureRequest {
            case_id: self.case_id.clone(),
            source_scope: captures.into_values().collect(),
            targets: self.targets.clone(),
            version_selection: self.version_selection.clone(),
            goals: self.goals.clone(),
            analysis_profiles: self.analysis_profiles.clone(),
            resource_policy: self.resource_policy.clone(),
            adapter_hints: self.adapter_hints.clone(),
        };
        request.validate()?;
        Ok(request)
    }
}
