mod binding;
mod input;

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Deserializer, Serialize};

use super::{
    canonical_identity, canonical_identity_digest, CanonicalIdentityError, StructureGoal,
    StructureImportOptions, StructureImportOptionsError, StructureRequest, StructureRequestError,
    StructureResourcePolicy, TargetSelector, VersionSelection,
};

pub use binding::InputCaptureBinding;
pub use input::{StructureInputRef, StructureIntakeRef};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureSubmission {
    pub case_id: String,
    pub inputs: Vec<StructureInputRef>,
    pub targets: Vec<TargetSelector>,
    pub version_selection: VersionSelection,
    pub goals: BTreeSet<StructureGoal>,
    pub analysis_profiles: BTreeSet<String>,
    pub resource_policy: StructureResourcePolicy,
    pub adapter_hints: BTreeSet<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub import_options: Option<StructureImportOptions>,
}

impl StructureSubmission {
    pub fn validate(&self) -> Result<(), StructureSubmissionError> {
        if self.inputs.is_empty() || self.inputs.len() > 1024 {
            return Err(StructureSubmissionError::Input);
        }
        super::selection::StructureSelection {
            case_id: &self.case_id,
            targets: &self.targets,
            version_selection: &self.version_selection,
            goals: &self.goals,
            analysis_profiles: &self.analysis_profiles,
            resource_policy: &self.resource_policy,
            adapter_hints: &self.adapter_hints,
        }
        .validate()?;
        let mut sources = BTreeMap::new();
        let mut tickets = BTreeMap::new();
        for input in &self.inputs {
            input.validate()?;
            if input.case_id() != self.case_id {
                return Err(StructureSubmissionError::Scope);
            }
            let identity = input.identity()?;
            if sources
                .insert(input.source_id(), identity.clone())
                .is_some_and(|known| known != identity)
            {
                return Err(StructureSubmissionError::ConflictingInput);
            }
            if let StructureInputRef::Intake { intake } = input {
                if tickets
                    .insert(&intake.ticket_id, identity.clone())
                    .is_some_and(|known| known != identity)
                {
                    return Err(StructureSubmissionError::ConflictingInput);
                }
            }
        }
        if let Some(selection) = self.version_selection.storage() {
            if self.import_options.is_some()
                || !self.targets.is_empty()
                || self.goals != BTreeSet::from([StructureGoal::Inventory])
                || !self.adapter_hints.contains("native-collection")
                || !tickets.is_empty()
                || selection
                    .windows
                    .keys()
                    .any(|id| !sources.contains_key(id.as_str()))
            {
                return Err(StructureSubmissionError::Scope);
            }
        }
        if let Some(options) = &self.import_options {
            options.validate_inputs(&self.inputs)?;
        }
        Ok(())
    }

    pub fn from_registered(request: &StructureRequest) -> Result<Self, StructureSubmissionError> {
        request.validate()?;
        let submission = Self {
            case_id: request.case_id.clone(),
            inputs: request
                .source_scope
                .iter()
                .cloned()
                .map(|capture| StructureInputRef::Registered { capture })
                .collect(),
            targets: request.targets.clone(),
            version_selection: request.version_selection.clone(),
            goals: request.goals.clone(),
            analysis_profiles: request.analysis_profiles.clone(),
            resource_policy: request.resource_policy.clone(),
            adapter_hints: request.adapter_hints.clone(),
            import_options: None,
        };
        submission.validate()?;
        Ok(submission)
    }

    pub fn identity(&self) -> Result<String, StructureSubmissionError> {
        Ok(canonical_identity(
            "structure-submission-v1",
            &self.canonicalized()?,
        )?)
    }

    pub fn fingerprint(&self) -> Result<String, StructureSubmissionError> {
        Ok(canonical_identity_digest(
            "structure-submission-v1",
            &self.canonicalized()?,
        )?)
    }

    pub fn canonicalized(&self) -> Result<Self, StructureSubmissionError> {
        self.validate()?;
        let mut normalized = self.clone();
        let inputs = self
            .inputs
            .iter()
            .map(|input| input.identity().map(|identity| (identity, input.clone())))
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        normalized.inputs = inputs.into_values().collect();
        let targets = self
            .targets
            .iter()
            .map(|target| {
                canonical_identity("target-selector-v1", target)
                    .map(|identity| (identity, target.clone()))
            })
            .collect::<Result<BTreeMap<_, _>, _>>()?;
        normalized.targets = targets.into_values().collect();
        if let Some(options) = &mut normalized.import_options {
            options
                .sources
                .sort_by(|left, right| left.source_id.cmp(&right.source_id));
        }
        Ok(normalized)
    }
}

impl<'de> Deserialize<'de> for StructureSubmission {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureSubmission",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            case_id: String,
            inputs: Vec<StructureInputRef>,
            targets: Vec<TargetSelector>,
            version_selection: VersionSelection,
            goals: BTreeSet<StructureGoal>,
            analysis_profiles: BTreeSet<String>,
            resource_policy: StructureResourcePolicy,
            adapter_hints: BTreeSet<String>,
            #[serde(default)]
            import_options: Option<StructureImportOptions>,
        }
        let submission = Record::deserialize(deserializer)?;
        submission.validate().map_err(serde::de::Error::custom)?;
        Ok(submission)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum StructureSubmissionError {
    #[error("structure submission input is invalid")]
    Input,
    #[error("structure submission input belongs to a different case")]
    Scope,
    #[error("structure submission contains conflicting input references")]
    ConflictingInput,
    #[error("structure submission capture binding does not match its authorized input")]
    Binding,
    #[error(transparent)]
    ImportOptions(#[from] StructureImportOptionsError),
    #[error(transparent)]
    Selection(#[from] StructureRequestError),
    #[error(transparent)]
    Identity(#[from] CanonicalIdentityError),
}
