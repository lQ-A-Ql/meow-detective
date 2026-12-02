use std::collections::BTreeSet;

use domain::{
    structure::{
        canonical_identity, canonical_identity_digest, AddressSpace, BackingVersionRef,
        SourceRevisionRef,
    },
    CaseId,
};

use super::LeafScheduleError;

/// Every unresolved host domain is this same `None` identity.
#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct HostIoDomainId {
    identity: Option<String>,
    devices: BTreeSet<String>,
}

impl HostIoDomainId {
    pub fn unknown() -> Self {
        Self::default()
    }

    pub fn known(value: impl Into<String>) -> Result<Self, LeafScheduleError> {
        let value = value.into();
        require_text(&value, "host_io_domain")?;
        Ok(Self {
            identity: Some(value.clone()),
            devices: BTreeSet::from([value]),
        })
    }

    pub fn from_devices(devices: BTreeSet<String>) -> Result<Self, LeafScheduleError> {
        if devices.is_empty() {
            return Err(LeafScheduleError::InvalidIdentity("host_storage_devices"));
        }
        for device in &devices {
            require_text(device, "host_storage_device")?;
        }
        let digest = canonical_identity_digest("host-io-device-set-v1", &devices)?;
        Ok(Self {
            identity: Some(format!("host-io-devices:{digest}")),
            devices,
        })
    }

    pub fn as_known(&self) -> Option<&str> {
        self.identity.as_deref()
    }

    pub fn device_keys(&self) -> &BTreeSet<String> {
        &self.devices
    }
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct GoalId(String);

impl GoalId {
    pub fn new(value: impl Into<String>) -> Result<Self, LeafScheduleError> {
        let value = value.into();
        require_text(&value, "goal_id")?;
        Ok(Self(value))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

/// A consumer's goal, subscription, and output target never enter the leaf key.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct ConsumerTarget {
    goal: GoalId,
    consumer_id: String,
    target_id: String,
}

impl ConsumerTarget {
    pub fn new(
        goal: GoalId,
        consumer_id: impl Into<String>,
        target_id: impl Into<String>,
    ) -> Result<Self, LeafScheduleError> {
        let consumer_id = consumer_id.into();
        let target_id = target_id.into();
        require_text(&consumer_id, "consumer_id")?;
        require_text(&target_id, "consumer_target")?;
        Ok(Self {
            goal,
            consumer_id,
            target_id,
        })
    }

    pub fn goal(&self) -> &GoalId {
        &self.goal
    }

    pub fn consumer_id(&self) -> &str {
        &self.consumer_id
    }

    pub fn target_id(&self) -> &str {
        &self.target_id
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafReadIdentity {
    pub case_id: CaseId,
    pub backing: BackingVersionRef,
    pub source_revision: SourceRevisionRef,
    pub file_version: Option<String>,
    pub space: AddressSpace,
    pub transform_identity: String,
    pub verification_unit: String,
    pub version_witness_sha256: String,
    pub policy_version: String,
}

/// Immutable, validated identity. Ranges and consumers are separate coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LeafReadKey {
    id: String,
    identity: LeafReadIdentity,
}

impl LeafReadKey {
    pub fn new(identity: LeafReadIdentity) -> Result<Self, LeafScheduleError> {
        identity.backing.validate()?;
        require_text(&identity.case_id.0, "case_id")?;
        require_text(&identity.source_revision.source_id, "source_id")?;
        require_text(&identity.transform_identity, "transform_identity")?;
        require_text(&identity.verification_unit, "verification_unit")?;
        require_text(&identity.policy_version, "policy_version")?;
        if identity.source_revision.case_id != identity.case_id.0
            || identity.backing.capture.source.case_id != identity.case_id.0
            || identity.source_revision.revision == 0
            || identity.source_revision != identity.backing.capture.source
        {
            return Err(LeafScheduleError::InvalidIdentity("source_revision"));
        }
        if let Some(version) = &identity.file_version {
            require_text(version, "file_version")?;
        }
        if identity.version_witness_sha256.len() != 64
            || !identity
                .version_witness_sha256
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(LeafScheduleError::InvalidIdentity("version_witness_sha256"));
        }
        let id = canonical_identity(
            "leaf-read-key-v1",
            &(
                &identity.case_id,
                &identity.backing,
                &identity.source_revision,
                &identity.file_version,
                identity.space,
                &identity.transform_identity,
                &identity.verification_unit,
                &identity.version_witness_sha256,
                &identity.policy_version,
            ),
        )?;
        Ok(Self { id, identity })
    }

    pub fn id(&self) -> &str {
        &self.id
    }

    pub fn identity(&self) -> &LeafReadIdentity {
        &self.identity
    }
}

fn require_text(value: &str, field: &'static str) -> Result<(), LeafScheduleError> {
    if value.trim().is_empty() {
        return Err(LeafScheduleError::InvalidIdentity(field));
    }
    Ok(())
}
