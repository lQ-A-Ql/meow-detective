use serde::{Deserialize, Serialize};

use super::{
    canonical_identity, AcquisitionId, NativeObjectId, NativeVersion, RevisionConsistency,
    SourceRevisionRef, StructureIdentityError,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectVersionId(pub String);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageObjectVersion {
    pub id: ObjectVersionId,
    pub native_object_id: NativeObjectId,
    pub acquisition_ids: Vec<AcquisitionId>,
    pub storage_object_id: String,
    pub adapter_version: String,
    pub policy_version: String,
    pub mapping_digest: String,
    pub parent_source_revisions: Vec<SourceRevisionRef>,
    pub native_versions: Vec<NativeVersion>,
    pub consistency: RevisionConsistency,
    pub version_kind: StorageObjectVersionKind,
}

impl StorageObjectVersion {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        native_object_id: NativeObjectId,
        acquisition_ids: Vec<AcquisitionId>,
        adapter_version: String,
        policy_version: String,
        mapping_digest: String,
        mut parent_source_revisions: Vec<SourceRevisionRef>,
        native_versions: Vec<NativeVersion>,
        consistency: RevisionConsistency,
        version_kind: StorageObjectVersionKind,
    ) -> Result<Self, StructureIdentityError> {
        if adapter_version.is_empty()
            || policy_version.is_empty()
            || acquisition_ids.is_empty()
            || native_versions.is_empty()
            || !crate::digest::is_digest_256(&mapping_digest)
        {
            return Err(StructureIdentityError::EmptyField {
                field: "storage_object_version",
            });
        }
        // Version identity and persistence share one parent set. Slots belong to the mapping.
        parent_source_revisions.sort_unstable();
        parent_source_revisions.dedup();
        let id = ObjectVersionId(object_version_id(
            &native_object_id,
            &acquisition_ids,
            &adapter_version,
            &policy_version,
            &mapping_digest,
            &parent_source_revisions,
            &native_versions,
            version_kind,
        )?);
        let storage_object_id = native_object_id.storage_object_id();
        Ok(Self {
            id,
            native_object_id,
            acquisition_ids,
            storage_object_id,
            adapter_version,
            policy_version,
            mapping_digest,
            parent_source_revisions,
            native_versions,
            consistency,
            version_kind,
        })
    }

    pub fn validate(&self) -> Result<(), StructureIdentityError> {
        if !self
            .parent_source_revisions
            .is_sorted_by(|left, right| left < right)
        {
            return Err(StructureIdentityError::ObjectVersionIdentity);
        }
        if self.id.0
            != object_version_id(
                &self.native_object_id,
                &self.acquisition_ids,
                &self.adapter_version,
                &self.policy_version,
                &self.mapping_digest,
                &self.parent_source_revisions,
                &self.native_versions,
                self.version_kind,
            )?
        {
            return Err(StructureIdentityError::ObjectVersionIdentity);
        }
        if self.storage_object_id != self.native_object_id.storage_object_id()
            || self.adapter_version.is_empty()
            || self.policy_version.is_empty()
            || self.acquisition_ids.is_empty()
            || self.native_versions.is_empty()
            || !crate::digest::is_digest_256(&self.mapping_digest)
        {
            return Err(StructureIdentityError::EmptyField {
                field: "storage_object_version",
            });
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StorageObjectVersionKind {
    DerivedOutput,
    NativeObservation,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StructureViewAttempt {
    pub derived_source_id: String,
    pub input_fingerprint: String,
    pub attempt_id: String,
    pub owner_id: String,
    pub generation: String,
    pub receipt: String,
}

impl StorageObjectVersionKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::DerivedOutput => "derived_output",
            Self::NativeObservation => "native_observation",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value {
            "derived_output" => Some(Self::DerivedOutput),
            "native_observation" => Some(Self::NativeObservation),
            _ => None,
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn object_version_id(
    native_object_id: &NativeObjectId,
    acquisition_ids: &[AcquisitionId],
    adapter_version: &str,
    policy_version: &str,
    mapping_digest: &str,
    parent_source_revisions: &[SourceRevisionRef],
    native_versions: &[NativeVersion],
    version_kind: StorageObjectVersionKind,
) -> Result<String, StructureIdentityError> {
    let object_id = native_object_id.storage_object_id();
    let mut acquisitions = acquisition_ids
        .iter()
        .map(AcquisitionId::as_str)
        .collect::<Vec<_>>();
    acquisitions.sort_unstable();
    acquisitions.dedup();
    #[derive(Serialize)]
    struct Identity<'a> {
        object_id: String,
        acquisitions: Vec<&'a str>,
        adapter_version: &'a str,
        policy_version: &'a str,
        mapping_digest: &'a str,
        parents: &'a [SourceRevisionRef],
        native_versions: &'a [NativeVersion],
        version_kind: StorageObjectVersionKind,
    }
    canonical_identity(
        "object-version-v3",
        &Identity {
            object_id,
            acquisitions,
            adapter_version,
            policy_version,
            mapping_digest,
            parents: parent_source_revisions,
            native_versions,
            version_kind,
        },
    )
    .map_err(|_| StructureIdentityError::InvalidDigest)
}
