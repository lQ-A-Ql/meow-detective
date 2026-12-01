use std::collections::BTreeSet;

use serde::{Deserialize, Deserializer, Serialize};

use super::{
    canonical_identity, canonical_identity_digest, CanonicalIdentityError, OperationModelError,
    OrderingRequirement, StructureBootstrapDefinition, StructureBootstrapError, StructureInputRef,
    StructureStage, StructureSubmissionError, WorkIdentity,
};

pub const BOOTSTRAP_ACTIVITY_SCHEMA_VERSION: u32 = 1;
pub const BOOTSTRAP_ACTIVITY_OPERATION: &str = "source-freeze";
pub const BOOTSTRAP_ACTIVITY_ADAPTER: &str = "structure-bootstrap";
pub const BOOTSTRAP_ACTIVITY_GOAL: &str = "freeze-authorized-input";
pub const MAX_BOOTSTRAP_ACTIVITY_DEPENDENCIES: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BootstrapActivityKind {
    SourceBootstrap,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BootstrapActivityDefinition {
    pub kind: BootstrapActivityKind,
    pub schema_version: u32,
    pub work: WorkIdentity,
    pub stage: StructureStage,
    pub bootstrap: StructureBootstrapDefinition,
    pub input_subject_id: String,
    pub dependencies: BTreeSet<String>,
}

impl BootstrapActivityDefinition {
    pub fn new(
        bootstrap: StructureBootstrapDefinition,
        adapter_version: impl Into<String>,
        policy_version: impl Into<String>,
        dependencies: BTreeSet<String>,
    ) -> Result<Self, BootstrapActivityError> {
        bootstrap.validate()?;
        let input = StructureInputRef::Intake {
            intake: bootstrap.input.clone(),
        };
        let input_subject_id = input.identity()?;
        let value = Self {
            kind: BootstrapActivityKind::SourceBootstrap,
            schema_version: BOOTSTRAP_ACTIVITY_SCHEMA_VERSION,
            work: WorkIdentity {
                operation_id: BOOTSTRAP_ACTIVITY_OPERATION.into(),
                adapter_id: BOOTSTRAP_ACTIVITY_ADAPTER.into(),
                adapter_version: adapter_version.into(),
                goal_id: BOOTSTRAP_ACTIVITY_GOAL.into(),
                // The authorized ticket is an input identity, with no registered capability.
                input_capability_versions: BTreeSet::from([input_subject_id.clone()]),
                selector_sha256: canonical_identity_digest(
                    "structure-bootstrap-input-selector-v1",
                    &input,
                )?,
                version_witness_sha256: bootstrap.identity()?,
                scope_witness_sha256: scope_digest(&bootstrap)?,
                ordering: OrderingRequirement::Unordered,
                policy_version: policy_version.into(),
            },
            stage: StructureStage::SourceFreeze,
            bootstrap,
            input_subject_id,
            dependencies,
        };
        value.validate()?;
        Ok(value)
    }

    pub fn key(&self) -> Result<String, BootstrapActivityError> {
        self.validate()?;
        Ok(canonical_identity("structure-work-v1", &self.work)?)
    }

    pub fn definition_digest(&self) -> Result<String, BootstrapActivityError> {
        self.validate()?;
        Ok(canonical_identity_digest(
            "structure-activity-definition-v1",
            self,
        )?)
    }

    pub fn validate(&self) -> Result<(), BootstrapActivityError> {
        self.bootstrap.validate()?;
        let key = self.work.key()?;
        let input = StructureInputRef::Intake {
            intake: self.bootstrap.input.clone(),
        };
        if self.schema_version != BOOTSTRAP_ACTIVITY_SCHEMA_VERSION
            || self.stage != StructureStage::SourceFreeze
            || self.work.operation_id != BOOTSTRAP_ACTIVITY_OPERATION
            || self.work.adapter_id != BOOTSTRAP_ACTIVITY_ADAPTER
            || self.work.goal_id != BOOTSTRAP_ACTIVITY_GOAL
            || self.work.ordering != OrderingRequirement::Unordered
            || self.input_subject_id != input.identity()?
            || self.work.input_capability_versions
                != BTreeSet::from([self.input_subject_id.clone()])
            || self.work.selector_sha256
                != canonical_identity_digest("structure-bootstrap-input-selector-v1", &input)?
            || self.work.version_witness_sha256 != self.bootstrap.identity()?
            || self.work.scope_witness_sha256 != scope_digest(&self.bootstrap)?
        {
            return Err(BootstrapActivityError::Binding);
        }
        if self.dependencies.len() > MAX_BOOTSTRAP_ACTIVITY_DEPENDENCIES {
            return Err(BootstrapActivityError::Dependencies);
        }
        for dependency in &self.dependencies {
            let digest = dependency
                .strip_prefix("structure-work-v1-")
                .ok_or(BootstrapActivityError::Dependencies)?;
            if dependency == &key
                || digest.len() != 64
                || !digest
                    .bytes()
                    .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
            {
                return Err(BootstrapActivityError::Dependencies);
            }
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for BootstrapActivityDefinition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "BootstrapActivityDefinition",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            kind: BootstrapActivityKind,
            schema_version: u32,
            work: WorkIdentity,
            stage: StructureStage,
            bootstrap: StructureBootstrapDefinition,
            input_subject_id: String,
            dependencies: BTreeSet<String>,
        }
        let value = Record::deserialize(deserializer)?;
        value.validate().map_err(serde::de::Error::custom)?;
        Ok(value)
    }
}

fn scope_digest(
    bootstrap: &StructureBootstrapDefinition,
) -> Result<String, CanonicalIdentityError> {
    canonical_identity_digest(
        "structure-bootstrap-authorized-scope-v1",
        &(
            &bootstrap.input.case_id,
            &bootstrap.input.acquisition_id,
            &bootstrap.request_sha256,
        ),
    )
}

#[derive(Debug, thiserror::Error)]
pub enum BootstrapActivityError {
    #[error("bootstrap activity schema or authorization binding is invalid")]
    Binding,
    #[error("bootstrap activity dependencies are invalid")]
    Dependencies,
    #[error(transparent)]
    Bootstrap(#[from] StructureBootstrapError),
    #[error(transparent)]
    Input(#[from] StructureSubmissionError),
    #[error(transparent)]
    Work(#[from] OperationModelError),
    #[error(transparent)]
    Canonical(#[from] CanonicalIdentityError),
}
