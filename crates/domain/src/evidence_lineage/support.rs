use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};

use crate::structure::{canonical_identity, NativeAlgorithmRef, ObjectVersionId};

use super::{validation, EvidenceLineageError, EvidenceRef, EvidenceScope, EvidenceScopeKind};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "MemberRecord")]
pub struct SupportMember {
    evidence: EvidenceRef,
    role: String,
    scope: EvidenceScope,
    slot: Option<u32>,
}

impl SupportMember {
    pub fn new(
        evidence: EvidenceRef,
        role: impl Into<String>,
        scope: EvidenceScope,
        slot: Option<u32>,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            evidence,
            role: role.into(),
            scope,
            slot,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn evidence(&self) -> &EvidenceRef {
        &self.evidence
    }

    pub fn role(&self) -> &str {
        &self.role
    }

    pub fn scope(&self) -> &EvidenceScope {
        &self.scope
    }

    pub fn slot(&self) -> Option<u32> {
        self.slot
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.evidence.validate_semantic()?;
        validation::text(&self.role, "support_role")?;
        self.scope.validate()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum SupportSemantics {
    AllRequired,
    SelectedReplica {
        selected: EvidenceRef,
        selection_witness_sha256: String,
    },
    NativeRecovery {
        algorithm: NativeAlgorithmRef,
        version_conditions: Vec<ObjectVersionId>,
    },
}

impl SupportSemantics {
    fn normalized(self) -> Result<Self, EvidenceLineageError> {
        Ok(match self {
            Self::AllRequired => Self::AllRequired,
            Self::SelectedReplica {
                selected,
                selection_witness_sha256,
            } => {
                selected.validate_semantic()?;
                validation::digest(&selection_witness_sha256, "selection_witness_sha256")?;
                Self::SelectedReplica {
                    selected,
                    selection_witness_sha256,
                }
            }
            Self::NativeRecovery {
                algorithm,
                version_conditions,
            } => {
                validation::text(&algorithm.id, "algorithm_id")?;
                validation::text(&algorithm.version, "algorithm_version")?;
                validation::digest(&algorithm.parameters_sha256, "parameters_sha256")?;
                validation::digest(&algorithm.version_witness_sha256, "version_witness_sha256")?;
                for version in &version_conditions {
                    validation::text(&version.0, "object_version_id")?;
                }
                let version_conditions = validation::canonical_set(
                    version_conditions,
                    validation::MAX_FACT_INPUTS,
                    "version_conditions",
                )?;
                Self::NativeRecovery {
                    algorithm,
                    version_conditions,
                }
            }
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", try_from = "GroupRecord")]
pub struct SupportGroup {
    scope: EvidenceScope,
    semantics: SupportSemantics,
    members: Vec<SupportMember>,
}

impl SupportGroup {
    pub fn new(
        scope: EvidenceScope,
        semantics: SupportSemantics,
        members: Vec<SupportMember>,
    ) -> Result<Self, EvidenceLineageError> {
        let value = Self {
            scope,
            semantics: semantics.normalized()?,
            members: validation::canonical_set(
                members,
                validation::MAX_FACT_INPUTS,
                "support_members",
            )?,
        };
        value.validate_normalized()?;
        Ok(value)
    }

    pub fn scope(&self) -> &EvidenceScope {
        &self.scope
    }

    pub fn semantics(&self) -> &SupportSemantics {
        &self.semantics
    }

    pub fn members(&self) -> &[SupportMember] {
        &self.members
    }

    pub fn case_id(&self) -> &str {
        self.members[0].evidence.case_id()
    }

    /// Only the selected replica is a necessary content input. Recovery helpers
    /// remain one joint group, with every recorded helper required.
    pub fn required_inputs(&self) -> Vec<&EvidenceRef> {
        self.members_with_requirement()
            .filter(|(_, required)| *required)
            .map(|(member, _)| member.evidence())
            .collect()
    }

    pub fn members_with_requirement(&self) -> impl Iterator<Item = (&SupportMember, bool)> {
        self.members.iter().map(|member| {
            let required = match &self.semantics {
                SupportSemantics::SelectedReplica { selected, .. } => member.evidence() == selected,
                _ => true,
            };
            (member, required)
        })
    }

    pub fn canonical_id(&self) -> Result<String, EvidenceLineageError> {
        self.validate()?;
        Ok(canonical_identity("evidence-support-group-v1", self)?)
    }

    pub fn validate(&self) -> Result<(), EvidenceLineageError> {
        self.validate_common()?;
        let mut identities = BTreeSet::new();
        for member in &self.members {
            if !identities.insert(canonical_identity("support-member-v1", member)?) {
                return Err(EvidenceLineageError::Duplicate {
                    field: "support_members",
                });
            }
        }
        if self.semantics.clone().normalized()? != self.semantics {
            return Err(EvidenceLineageError::InvalidSupportGroup);
        }
        self.validate_semantics_constraints()?;
        Ok(())
    }

    pub(crate) fn validate_normalized(&self) -> Result<(), EvidenceLineageError> {
        self.validate_common()?;
        self.validate_semantics_constraints()?;
        Ok(())
    }

    fn validate_common(&self) -> Result<(), EvidenceLineageError> {
        self.scope.validate()?;
        validation::bounded(
            self.members.len(),
            validation::MAX_FACT_INPUTS,
            "support_members",
        )?;
        for member in &self.members {
            member.validate()?;
            validation::same_case(self.case_id(), member.evidence.case_id())?;
        }
        Ok(())
    }

    fn validate_semantics_constraints(&self) -> Result<(), EvidenceLineageError> {
        match &self.semantics {
            SupportSemantics::AllRequired => {}
            SupportSemantics::SelectedReplica { selected, .. } => {
                let count = self
                    .members
                    .iter()
                    .filter(|member| &member.evidence == selected)
                    .count();
                if count != 1 {
                    return Err(EvidenceLineageError::InvalidSupportGroup);
                }
            }
            SupportSemantics::NativeRecovery { .. } => {
                let slots = self
                    .members
                    .iter()
                    .filter_map(SupportMember::slot)
                    .collect::<BTreeSet<_>>();
                if slots.len() != self.members.len()
                    || matches!(
                        self.scope.kind(),
                        EvidenceScopeKind::Subject | EvidenceScopeKind::Relation
                    )
                    || self.members.iter().any(|member| {
                        matches!(
                            member.scope.kind(),
                            EvidenceScopeKind::Subject | EvidenceScopeKind::Relation
                        )
                    })
                {
                    return Err(EvidenceLineageError::InvalidSupportGroup);
                }
            }
        }
        Ok(())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct MemberRecord {
    evidence: EvidenceRef,
    role: String,
    scope: EvidenceScope,
    slot: Option<u32>,
}

impl TryFrom<MemberRecord> for SupportMember {
    type Error = EvidenceLineageError;

    fn try_from(value: MemberRecord) -> Result<Self, Self::Error> {
        Self::new(value.evidence, value.role, value.scope, value.slot)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct GroupRecord {
    scope: EvidenceScope,
    semantics: SupportSemantics,
    members: Vec<SupportMember>,
}

impl TryFrom<GroupRecord> for SupportGroup {
    type Error = EvidenceLineageError;

    fn try_from(value: GroupRecord) -> Result<Self, Self::Error> {
        Self::new(value.scope, value.semantics, value.members)
    }
}

impl<'de> Deserialize<'de> for SupportSemantics {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            tag = "kind",
            rename_all = "snake_case",
            rename_all_fields = "camelCase",
            deny_unknown_fields
        )]
        enum Record {
            AllRequired {},
            SelectedReplica {
                selected: EvidenceRef,
                selection_witness_sha256: String,
            },
            NativeRecovery {
                algorithm: NativeAlgorithmRef,
                version_conditions: Vec<ObjectVersionId>,
            },
        }
        let semantics = match Record::deserialize(deserializer)? {
            Record::AllRequired {} => Self::AllRequired,
            Record::SelectedReplica {
                selected,
                selection_witness_sha256,
            } => Self::SelectedReplica {
                selected,
                selection_witness_sha256,
            },
            Record::NativeRecovery {
                algorithm,
                version_conditions,
            } => Self::NativeRecovery {
                algorithm,
                version_conditions,
            },
        };
        semantics.normalized().map_err(serde::de::Error::custom)
    }
}
