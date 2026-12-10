use serde::{Deserialize, Deserializer, Serialize};

use crate::structure::{canonical_identity_digest, canonical_identity_pair, NativeVersion};

use super::assertion_identity::ASSERTION_DOMAIN;
use super::{
    native_version, validation, AssertionIdentity, EvidenceLineageError, EvidenceRef,
    EvidenceScope, SupportGroup, SupportSemantics,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Confidence {
    Candidate,
    Corroborated,
    Proven,
    Conflicted,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct AssertionDefinition {
    pub case_id: String,
    pub logical_key: String,
    pub subject: EvidenceRef,
    pub predicate: String,
    pub scope: EvidenceScope,
    pub native_versions: Vec<NativeVersion>,
    pub fixed_inputs: Vec<EvidenceRef>,
    pub support_groups: Vec<SupportGroup>,
    pub confidence: Confidence,
    pub assessment_rule: String,
    pub parser_id: String,
    pub parser_version: String,
    pub policy_version: String,
    pub payload: serde_json::Value,
}

impl AssertionDefinition {
    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.validate_common(false)?;
        validation::canonical_set(
            self.fixed_inputs.clone(),
            validation::MAX_FACT_INPUTS,
            "fixed_inputs",
        )?;
        validation::canonical_set(
            self.support_groups.clone(),
            validation::MAX_SUPPORT_GROUPS,
            "support_groups",
        )?;
        validation::canonical_set(
            self.native_versions.clone(),
            validation::MAX_FACT_INPUTS,
            "native_versions",
        )?;
        Ok(())
    }

    fn validate_common(&self, normalized: bool) -> Result<(), EvidenceLineageError> {
        for (value, field) in [
            (self.case_id.as_str(), "case_id"),
            (self.logical_key.as_str(), "logical_key"),
            (self.predicate.as_str(), "predicate"),
            (self.assessment_rule.as_str(), "assessment_rule"),
            (self.parser_id.as_str(), "parser_id"),
            (self.parser_version.as_str(), "parser_version"),
            (self.policy_version.as_str(), "policy_version"),
        ] {
            validation::text(value, field)?;
        }
        self.subject.validate_semantic()?;
        validation::same_case(&self.case_id, self.subject.case_id())?;
        self.scope.validate()?;
        for input in &self.fixed_inputs {
            input.validate_semantic()?;
            validation::same_case(&self.case_id, input.case_id())?;
        }
        self.validate_supports(normalized)?;
        for version in &self.native_versions {
            native_version::validate(version)?;
        }
        canonical_identity_digest("evidence-assertion-payload-v1", &self.payload)?;
        Ok(())
    }

    fn validate_supports(&self, normalized: bool) -> Result<(), EvidenceLineageError> {
        for group in &self.support_groups {
            if normalized {
                group.validate_normalized()?;
            } else {
                group.validate()?;
            }
            validation::same_case(&self.case_id, group.case_id())?;
            for member in group.members() {
                if !self.fixed_inputs.contains(member.evidence()) {
                    return Err(EvidenceLineageError::MissingFixedInput);
                }
            }
            if let SupportSemantics::NativeRecovery {
                version_conditions, ..
            } = group.semantics()
            {
                for condition in version_conditions {
                    if !self
                        .fixed_inputs
                        .iter()
                        .any(|input| input.object_version_id() == Some(condition))
                    {
                        return Err(EvidenceLineageError::MissingFixedInput);
                    }
                }
            }
        }
        Ok(())
    }

    fn normalized(mut self) -> Result<Self, EvidenceLineageError> {
        self.fixed_inputs = validation::canonical_set(
            self.fixed_inputs,
            validation::MAX_FACT_INPUTS,
            "fixed_inputs",
        )?;
        self.support_groups = validation::canonical_set(
            self.support_groups,
            validation::MAX_SUPPORT_GROUPS,
            "support_groups",
        )?;
        self.native_versions = validation::canonical_set(
            self.native_versions,
            validation::MAX_FACT_INPUTS,
            "native_versions",
        )?;
        self.payload.sort_all_objects();
        self.validate_common(true)?;
        Ok(self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "VersionRecord")]
pub struct AssertionSemanticVersion {
    identity: AssertionIdentity,
    content_sha256: String,
    definition: AssertionDefinition,
}

impl AssertionSemanticVersion {
    pub fn new(definition: AssertionDefinition) -> Result<Self, EvidenceLineageError> {
        let definition = definition.normalized()?;
        Self::from_normalized(definition)
    }

    fn from_normalized(definition: AssertionDefinition) -> Result<Self, EvidenceLineageError> {
        let (version_id, content_sha256) = canonical_identity_pair(
            ASSERTION_DOMAIN,
            "evidence-assertion-content-v1",
            &definition,
        )?;
        let identity = AssertionIdentity::new(
            definition.case_id.clone(),
            definition.logical_key.clone(),
            version_id,
        )?;
        Ok(Self {
            identity,
            content_sha256,
            definition,
        })
    }

    pub fn identity(&self) -> &AssertionIdentity {
        &self.identity
    }

    pub fn content_sha256(&self) -> &str {
        &self.content_sha256
    }

    pub fn definition(&self) -> &AssertionDefinition {
        &self.definition
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        let expected = Self::new(self.definition.clone())?;
        if self != &expected {
            return Err(EvidenceLineageError::IdentityMismatch);
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct VersionRecord {
    identity: AssertionIdentity,
    content_sha256: String,
    definition: AssertionDefinition,
}

impl TryFrom<VersionRecord> for AssertionSemanticVersion {
    type Error = EvidenceLineageError;

    fn try_from(record: VersionRecord) -> Result<Self, Self::Error> {
        let expected = Self::from_normalized(record.definition)?;
        if expected.identity != record.identity || expected.content_sha256 != record.content_sha256
        {
            return Err(EvidenceLineageError::IdentityMismatch);
        }
        Ok(expected)
    }
}

impl<'de> Deserialize<'de> for AssertionDefinition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "AssertionDefinition",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            case_id: String,
            logical_key: String,
            subject: EvidenceRef,
            predicate: String,
            scope: EvidenceScope,
            #[serde(deserialize_with = "native_version::deserialize_versions")]
            native_versions: Vec<NativeVersion>,
            fixed_inputs: Vec<EvidenceRef>,
            support_groups: Vec<SupportGroup>,
            confidence: Confidence,
            assessment_rule: String,
            parser_id: String,
            parser_version: String,
            policy_version: String,
            payload: serde_json::Value,
        }
        Record::deserialize(deserializer)?
            .normalized()
            .map_err(serde::de::Error::custom)
    }
}
