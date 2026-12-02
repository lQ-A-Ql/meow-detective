use super::*;
use crate::dto::evidence_lineage::{
    validation::{decimal, digest, object},
    EvidenceLineageDtoError,
};

type Result<T = ()> = std::result::Result<T, EvidenceLineageDtoError>;

fn text(value: &str) -> Result {
    if value.trim().is_empty() || value.len() > 4096 || value.chars().any(char::is_control) {
        return Err(EvidenceLineageDtoError::Json);
    }
    Ok(())
}

impl EvidenceLineageReferenceDto {
    pub fn validate(&self) -> Result {
        object(&self.reference_json)?;
        text(&self.case_id)?;
        for value in [
            &self.source_id,
            &self.generation,
            &self.local_id,
            &self.observation_id,
            &self.object_version_id,
            &self.assertion_version_id,
            &self.receipt_id,
        ]
        .into_iter()
        .flatten()
        {
            text(value)?;
        }
        if self.source_id.is_some() != self.revision.is_some() {
            return Err(EvidenceLineageDtoError::Json);
        }
        if let Some(revision) = &self.revision {
            if decimal(revision)? == 0 {
                return Err(EvidenceLineageDtoError::Decimal);
            }
        }
        let source = self.source_id.is_some() && self.revision.is_some();
        let valid = match self.kind {
            EvidenceLineageKindDto::SourceRevision => source,
            EvidenceLineageKindDto::Observation => source && self.observation_id.is_some(),
            EvidenceLineageKindDto::ObjectVersion => self.object_version_id.is_some(),
            EvidenceLineageKindDto::Assertion => self.assertion_version_id.is_some(),
            EvidenceLineageKindDto::Receipt => {
                source && self.generation.is_some() && self.receipt_id.is_some()
            }
            EvidenceLineageKindDto::File
            | EvidenceLineageKindDto::Artifact
            | EvidenceLineageKindDto::Timeline
            | EvidenceLineageKindDto::Finding
            | EvidenceLineageKindDto::Report
            | EvidenceLineageKindDto::Target => {
                source && self.generation.is_some() && self.local_id.is_some()
            }
        };
        if !valid {
            return Err(EvidenceLineageDtoError::Json);
        }
        Ok(())
    }
}

impl EvidenceLineageScopeDto {
    pub fn validate(&self) -> Result {
        if self.ranges.len() > 4096 {
            return Err(EvidenceLineageDtoError::Budget);
        }
        let size = self.target_size.as_deref().map(decimal).transpose()?;
        if matches!(self.space, EvidenceLineageScopeKindDto::Bytes) != size.is_some() {
            return Err(EvidenceLineageDtoError::Json);
        }
        let named = matches!(
            self.space,
            EvidenceLineageScopeKindDto::Namespace
                | EvidenceLineageScopeKindDto::Keys
                | EvidenceLineageScopeKindDto::Events
                | EvidenceLineageScopeKindDto::Runtime
        );
        if named != self.name.is_some() || named != self.selector_sha256.is_some() {
            return Err(EvidenceLineageDtoError::Json);
        }
        for range in &self.ranges {
            let start = decimal(&range.start)?;
            let length = decimal(&range.length)?;
            if length == 0
                || !start
                    .checked_add(length)
                    .zip(size)
                    .is_some_and(|(end, size)| end <= size)
            {
                return Err(EvidenceLineageDtoError::Decimal);
            }
        }
        if let Some(name) = &self.name {
            text(name)?;
        }
        if let Some(selector) = &self.selector_sha256 {
            digest(selector)?;
        }
        Ok(())
    }
}

impl EvidenceLineageFactSummaryDto {
    pub fn validate(&self) -> Result {
        self.subject.validate()?;
        self.scope.validate()?;
        for value in [
            &self.predicate,
            &self.assessment_rule,
            &self.parser_id,
            &self.parser_version,
            &self.policy_version,
        ] {
            text(value)?;
        }
        if self.native_versions.len() > 4096 {
            return Err(EvidenceLineageDtoError::Budget);
        }
        for version in &self.native_versions {
            object(version)?;
        }
        Ok(())
    }
}

impl EvidenceLineageSupportSummaryDto {
    pub fn validate(&self) -> Result {
        text(&self.link_id)?;
        text(&self.assertion_version_id)?;
        self.subject.validate()?;
        self.input.validate()?;
        if self.group.is_some() != self.member.is_some() {
            return Err(EvidenceLineageDtoError::Json);
        }
        if let Some(group) = &self.group {
            text(&group.group_id)?;
            group.scope.validate()?;
            if decimal(&group.member_count)? == 0 {
                return Err(EvidenceLineageDtoError::Decimal);
            }
            match &group.semantics {
                EvidenceLineageSupportSemanticsDto::AllRequired => {}
                EvidenceLineageSupportSemanticsDto::SelectedReplica {
                    selected,
                    selection_witness_sha256,
                } => {
                    selected.validate()?;
                    digest(selection_witness_sha256)?;
                }
                EvidenceLineageSupportSemanticsDto::NativeRecovery {
                    algorithm_id,
                    algorithm_version,
                    parameters_sha256,
                    version_witness_sha256,
                    version_conditions,
                } => {
                    text(algorithm_id)?;
                    text(algorithm_version)?;
                    digest(parameters_sha256)?;
                    digest(version_witness_sha256)?;
                    for version in version_conditions {
                        text(version)?;
                    }
                }
            }
        }
        if let Some(member) = &self.member {
            text(&member.role)?;
            member.scope.validate()?;
        }
        Ok(())
    }
}

impl EvidenceLineageExecutionSummaryDto {
    pub fn validate(&self) -> Result {
        self.subject.validate()?;
        self.scope.validate()?;
        for value in [
            &self.link_id,
            &self.run_id,
            &self.work_key,
            &self.attempt_id,
            &self.receipt_id,
        ] {
            text(value)?;
        }
        if let Some(coverage) = &self.coverage {
            coverage
                .validate()
                .map_err(|_| EvidenceLineageDtoError::Json)?;
        }
        Ok(())
    }
}

impl EvidenceLineageNodeSummaryDto {
    pub fn validate(&self) -> Result {
        self.reference.validate()?;
        if let EvidenceLineageAvailabilityDto::Unavailable { gaps } = &self.availability {
            if gaps.is_empty() || gaps.len() > 4096 {
                return Err(EvidenceLineageDtoError::Budget);
            }
            for gap in gaps {
                gap.subject.validate()?;
            }
        }
        Ok(())
    }
}
