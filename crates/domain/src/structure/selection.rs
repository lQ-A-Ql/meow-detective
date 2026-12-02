use std::collections::BTreeSet;

use super::{
    StructureGoal, StructureRequestError, StructureResourcePolicy, TargetSelector, VersionSelection,
};

pub(super) struct StructureSelection<'a> {
    pub case_id: &'a str,
    pub targets: &'a [TargetSelector],
    pub version_selection: &'a VersionSelection,
    pub goals: &'a BTreeSet<StructureGoal>,
    pub analysis_profiles: &'a BTreeSet<String>,
    pub resource_policy: &'a StructureResourcePolicy,
    pub adapter_hints: &'a BTreeSet<String>,
}

impl StructureSelection<'_> {
    pub fn validate(&self) -> Result<(), StructureRequestError> {
        if self.case_id.trim().is_empty() || self.targets.len() > 4096 || self.goals.is_empty() {
            return Err(StructureRequestError::Scope);
        }
        for target in self.targets {
            target
                .validate()
                .map_err(|_| StructureRequestError::Target)?;
        }
        self.version_selection
            .validate()
            .map_err(|_| StructureRequestError::Version)?;
        for value in self.analysis_profiles.iter().chain(self.adapter_hints) {
            if value.trim().is_empty() || value.chars().any(char::is_control) {
                return Err(StructureRequestError::EmptyLabel);
            }
        }
        if self.goals.contains(&StructureGoal::Analyze) && self.analysis_profiles.is_empty() {
            return Err(StructureRequestError::MissingAnalysisProfile);
        }
        if self.targets.is_empty()
            && !self.goals.contains(&StructureGoal::Inventory)
            && !self.goals.contains(&StructureGoal::Analyze)
        {
            return Err(StructureRequestError::Target);
        }
        self.resource_policy.validate()
    }
}
