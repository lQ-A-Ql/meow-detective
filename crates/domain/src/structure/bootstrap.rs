use serde::{Deserialize, Deserializer, Serialize};

use super::{
    canonical_identity_digest, ByteRangeSet, CanonicalIdentityError, SourceCaptureRef,
    StructureIntakeRef, TargetFailure,
};

mod observation;
pub use observation::StructureBootstrapObservationReceipt;

pub const STRUCTURE_BOOTSTRAP_SCHEMA: u32 = 1;
pub const MAX_BOOTSTRAP_PHYSICAL_MEMBERS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StructureBootstrapSourceKind {
    RawFile,
    E01File,
    FlatVmdk,
    VirtualDiskFile,
    LocalDisk,
    LogicalDirectory,
    LogicalArchive,
    AndroidSparse,
    NestedRange,
}

impl StructureBootstrapSourceKind {
    pub fn requires_observation(self) -> bool {
        matches!(
            self,
            Self::LocalDisk
                | Self::LogicalDirectory
                | Self::LogicalArchive
                | Self::AndroidSparse
                | Self::NestedRange
        )
    }

    pub fn data_source_kind(self) -> crate::DataSourceKind {
        use crate::DataSourceKind;
        match self {
            Self::RawFile | Self::FlatVmdk | Self::VirtualDiskFile => DataSourceKind::Raw,
            Self::E01File => DataSourceKind::E01,
            Self::LocalDisk => DataSourceKind::LocalDisk,
            Self::LogicalDirectory => DataSourceKind::LogicalDirectory,
            Self::LogicalArchive => DataSourceKind::LogicalArchive,
            Self::AndroidSparse => DataSourceKind::AndroidSparse,
            Self::NestedRange => DataSourceKind::NestedRange,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureBootstrapDefinition {
    pub schema_version: u32,
    pub input: StructureIntakeRef,
    pub request_sha256: String,
    pub source_kind: StructureBootstrapSourceKind,
}

impl StructureBootstrapDefinition {
    pub fn validate(&self) -> Result<(), StructureBootstrapError> {
        if self.schema_version != STRUCTURE_BOOTSTRAP_SCHEMA {
            return Err(StructureBootstrapError::Schema);
        }
        self.input
            .validate()
            .map_err(|_| StructureBootstrapError::Authorization)?;
        digest(&self.request_sha256)?;
        Ok(())
    }

    pub fn identity(&self) -> Result<String, StructureBootstrapError> {
        self.validate()?;
        Ok(canonical_identity_digest(
            "structure-bootstrap-definition-v1",
            self,
        )?)
    }
}

impl<'de> Deserialize<'de> for StructureBootstrapDefinition {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureBootstrapDefinition",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            schema_version: u32,
            input: StructureIntakeRef,
            request_sha256: String,
            source_kind: StructureBootstrapSourceKind,
        }
        let value = Record::deserialize(deserializer)?;
        value.validate().map_err(serde::de::Error::custom)?;
        Ok(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BootstrapLogicalIdentity {
    pub logical_size: u64,
    pub logical_sha256: String,
    pub verified_ranges: ByteRangeSet,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BootstrapPhysicalMember {
    pub member_index: u32,
    pub byte_length: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BootstrapPhysicalIdentity {
    pub metadata_identity: String,
    pub content_manifest_sha256: String,
    pub members: Vec<BootstrapPhysicalMember>,
}

/// Immutable capture evidence. Live ownership and input validity are checked by the service.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureBootstrapReceipt {
    pub id: String,
    pub definition: StructureBootstrapDefinition,
    pub capture: SourceCaptureRef,
    pub owner_id: String,
    pub logical: BootstrapLogicalIdentity,
    pub physical: BootstrapPhysicalIdentity,
}

impl StructureBootstrapReceipt {
    pub fn new(
        definition: StructureBootstrapDefinition,
        capture: SourceCaptureRef,
        owner_id: String,
        logical: BootstrapLogicalIdentity,
        physical: BootstrapPhysicalIdentity,
    ) -> Result<Self, StructureBootstrapError> {
        let mut value = Self {
            id: String::new(),
            definition,
            capture,
            owner_id,
            logical,
            physical,
        };
        value.validate_content()?;
        value.id = value.canonical_id()?;
        Ok(value)
    }

    pub fn validate(&self) -> Result<(), StructureBootstrapError> {
        self.validate_content()?;
        if self.id != self.canonical_id()? {
            return Err(StructureBootstrapError::IdentityMismatch);
        }
        Ok(())
    }

    pub fn canonical_id(&self) -> Result<String, StructureBootstrapError> {
        Ok(canonical_identity_digest(
            "structure-bootstrap-receipt-v1",
            &(
                &self.definition,
                &self.capture,
                &self.owner_id,
                &self.logical,
                &self.physical,
            ),
        )?)
    }

    fn validate_content(&self) -> Result<(), StructureBootstrapError> {
        validate_binding(&self.definition, &self.capture, &self.owner_id)?;
        validate_logical(&self.logical)?;
        validate_physical(&self.physical)?;
        match self.definition.source_kind {
            StructureBootstrapSourceKind::RawFile => {
                if self.physical.members.len() != 1
                    || self.physical.members[0].byte_length != self.logical.logical_size
                    || self.physical.members[0].sha256 != self.logical.logical_sha256
                {
                    return Err(StructureBootstrapError::PhysicalIdentity);
                }
            }
            StructureBootstrapSourceKind::E01File => {
                if self.logical.logical_size == 0
                    || self
                        .physical
                        .members
                        .iter()
                        .any(|member| member.byte_length == 0)
                {
                    return Err(StructureBootstrapError::PhysicalIdentity);
                }
            }
            StructureBootstrapSourceKind::FlatVmdk => {
                if self.physical.members.len() != 2 || self.logical.logical_size == 0 {
                    return Err(StructureBootstrapError::PhysicalIdentity);
                }
            }
            StructureBootstrapSourceKind::VirtualDiskFile => {
                if self.logical.logical_size == 0 {
                    return Err(StructureBootstrapError::PhysicalIdentity);
                }
            }
            _ => return Err(StructureBootstrapError::UnsupportedSource),
        }
        Ok(())
    }
}

impl<'de> Deserialize<'de> for StructureBootstrapReceipt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            remote = "StructureBootstrapReceipt",
            rename_all = "camelCase",
            deny_unknown_fields
        )]
        struct Record {
            id: String,
            definition: StructureBootstrapDefinition,
            capture: SourceCaptureRef,
            owner_id: String,
            logical: BootstrapLogicalIdentity,
            physical: BootstrapPhysicalIdentity,
        }
        let value = Record::deserialize(deserializer)?;
        value.validate().map_err(serde::de::Error::custom)?;
        Ok(value)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(
    tag = "state",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum StructureBootstrapResult {
    Frozen {
        receipt: Box<StructureBootstrapReceipt>,
    },
    Observed {
        receipt: Box<StructureBootstrapObservationReceipt>,
    },
    Failed {
        definition: StructureBootstrapDefinition,
        failure: TargetFailure,
    },
}

impl StructureBootstrapResult {
    pub fn definition(&self) -> &StructureBootstrapDefinition {
        match self {
            Self::Frozen { receipt } => &receipt.definition,
            Self::Observed { receipt } => &receipt.definition,
            Self::Failed { definition, .. } => definition,
        }
    }

    pub fn validate(&self) -> Result<(), StructureBootstrapError> {
        match self {
            Self::Frozen { receipt } => receipt.validate(),
            Self::Observed { receipt } => receipt.validate(),
            Self::Failed {
                definition,
                failure,
            } => {
                definition.validate()?;
                failure
                    .validate()
                    .map_err(|_| StructureBootstrapError::Failure)?;
                Ok(())
            }
        }
    }

    pub fn capture(&self) -> Option<&SourceCaptureRef> {
        match self {
            Self::Frozen { receipt } => Some(&receipt.capture),
            Self::Observed { receipt } => Some(&receipt.capture),
            Self::Failed { .. } => None,
        }
    }

    pub fn receipt_id(&self) -> Option<&str> {
        match self {
            Self::Frozen { receipt } => Some(&receipt.id),
            Self::Observed { receipt } => Some(&receipt.id),
            Self::Failed { .. } => None,
        }
    }

    pub fn producer_owner_id(&self) -> Option<&str> {
        match self {
            Self::Frozen { receipt } => Some(&receipt.owner_id),
            Self::Observed { receipt } => Some(&receipt.owner_id),
            Self::Failed { .. } => None,
        }
    }

    pub fn failure(&self) -> Option<&TargetFailure> {
        match self {
            Self::Failed { failure, .. } => Some(failure),
            _ => None,
        }
    }
}

impl<'de> Deserialize<'de> for StructureBootstrapResult {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(
            tag = "state",
            rename_all = "snake_case",
            rename_all_fields = "camelCase",
            deny_unknown_fields
        )]
        enum Record {
            Frozen {
                receipt: Box<StructureBootstrapReceipt>,
            },
            Observed {
                receipt: Box<StructureBootstrapObservationReceipt>,
            },
            Failed {
                definition: StructureBootstrapDefinition,
                failure: TargetFailure,
            },
        }
        let value = match Record::deserialize(deserializer)? {
            Record::Frozen { receipt } => Self::Frozen { receipt },
            Record::Observed { receipt } => Self::Observed { receipt },
            Record::Failed {
                definition,
                failure,
            } => Self::Failed {
                definition,
                failure,
            },
        };
        value.validate().map_err(serde::de::Error::custom)?;
        Ok(value)
    }
}

fn validate_binding(
    definition: &StructureBootstrapDefinition,
    capture: &SourceCaptureRef,
    owner: &str,
) -> Result<(), StructureBootstrapError> {
    definition.validate()?;
    capture
        .validate()
        .map_err(|_| StructureBootstrapError::CaptureMismatch)?;
    let input = &definition.input;
    if capture.source.case_id != input.case_id
        || capture.source.source_id != input.source_id
        || capture.acquisition_id != input.acquisition_id
    {
        return Err(StructureBootstrapError::CaptureMismatch);
    }
    text(owner)
}

fn validate_logical(value: &BootstrapLogicalIdentity) -> Result<(), StructureBootstrapError> {
    digest(&value.logical_sha256)?;
    value
        .verified_ranges
        .validate()
        .map_err(|_| StructureBootstrapError::LogicalCoverage)?;
    let ranges = value.verified_ranges.ranges();
    if value.verified_ranges.target_size() != value.logical_size
        || ranges.len() != 1
        || ranges[0].start() != 0
        || ranges[0].length() != value.logical_size
    {
        return Err(StructureBootstrapError::LogicalCoverage);
    }
    Ok(())
}

fn validate_physical(value: &BootstrapPhysicalIdentity) -> Result<(), StructureBootstrapError> {
    let snapshot_digest = value
        .metadata_identity
        .strip_prefix("metadata-v2:")
        .ok_or(StructureBootstrapError::PhysicalIdentity)?;
    digest(snapshot_digest)?;
    digest(&value.content_manifest_sha256)?;
    if value.members.is_empty() || value.members.len() > MAX_BOOTSTRAP_PHYSICAL_MEMBERS {
        return Err(StructureBootstrapError::PhysicalIdentity);
    }
    let mut total = 0u64;
    for (index, member) in value.members.iter().enumerate() {
        if member.member_index as usize != index {
            return Err(StructureBootstrapError::PhysicalIdentity);
        }
        total = total
            .checked_add(member.byte_length)
            .ok_or(StructureBootstrapError::PhysicalIdentity)?;
        digest(&member.sha256)?;
    }
    Ok(())
}

fn digest(value: &str) -> Result<(), StructureBootstrapError> {
    if value.len() != 64
        || !value
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(StructureBootstrapError::Digest);
    }
    Ok(())
}

fn text(value: &str) -> Result<(), StructureBootstrapError> {
    if value.trim().is_empty() || value.len() > 1024 || value.chars().any(char::is_control) {
        return Err(StructureBootstrapError::Authorization);
    }
    Ok(())
}

#[derive(Debug, thiserror::Error)]
pub enum StructureBootstrapError {
    #[error("structure bootstrap schema is unsupported")]
    Schema,
    #[error("structure bootstrap authorization is invalid")]
    Authorization,
    #[error("structure bootstrap SHA256 is invalid")]
    Digest,
    #[error("structure bootstrap capture differs from its authorization")]
    CaptureMismatch,
    #[error("structure bootstrap logical verification is incomplete")]
    LogicalCoverage,
    #[error("structure bootstrap physical identity is invalid")]
    PhysicalIdentity,
    #[error("structure bootstrap source does not support freezing")]
    UnsupportedSource,
    #[error("structure bootstrap observation does not match its native content")]
    Observation,
    #[error("structure bootstrap record identity differs from its contents")]
    IdentityMismatch,
    #[error("structure bootstrap failure is invalid")]
    Failure,
    #[error(transparent)]
    Canonical(#[from] CanonicalIdentityError),
}
