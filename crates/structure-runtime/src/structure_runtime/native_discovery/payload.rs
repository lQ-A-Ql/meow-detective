use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    ActivitySubject, CapabilityRef, NativeObservation, SourceCaptureRef, StorageObjectVersion,
};
use evidence_access::datasource_service::ImageCollectionCatalogSnapshot;
use evidence_access::storage_pools::BtrfsPoolPlan;
use evidence_access::storage_pools::LvmVolumePlan;
use evidence_access::storage_pools::MdRaidArrayPlan;
use persistence_sqlite::repositories::CatalogPublication;
use serde::{Deserialize, Serialize};

use super::super::{frontier::CapabilityEntry, RuntimeError};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeInputBinding {
    pub capture: SourceCaptureRef,
    pub capability: CapabilityRef,
}

impl NativeInputBinding {
    pub(crate) fn subject(
        inputs: &[Self],
        descriptor: &super::super::ExecutableDescriptor,
    ) -> Result<ActivitySubject, RuntimeError> {
        let members = inputs
            .iter()
            .map(|input| domain::structure::InputSetMember {
                capture: input.capture.clone(),
                capability_id: input.capability.id.clone(),
            })
            .collect();
        let revision = domain::structure::InputSetRevision::new(
            &descriptor.operation_id,
            &descriptor.adapter_version,
            members,
        )
        .map_err(|_| RuntimeError::InvalidDefinition)?;
        Ok(ActivitySubject::InputSet { revision })
    }

    pub(crate) fn matches_set(inputs: &[Self], subject: &ActivitySubject) -> bool {
        let ActivitySubject::InputSet { revision } = subject else {
            return false;
        };
        revision.members().len() == inputs.len()
            && inputs.iter().all(|input| {
                let members = revision.members();
                members
                    .binary_search_by(|member| {
                        member
                            .capture
                            .source
                            .source_id
                            .cmp(&input.capture.source.source_id)
                    })
                    .is_ok_and(|i| {
                        members[i].capture == input.capture
                            && members[i].capability_id == input.capability.id
                    })
            })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    content = "plan",
    rename_all = "snake_case",
    deny_unknown_fields
)]
pub enum NativeStoragePlan {
    Md(MdRaidArrayPlan),
    Lvm(LvmVolumePlan),
    Btrfs(BtrfsPoolPlan),
}

impl NativeStoragePlan {
    pub fn fingerprint(&self) -> Result<String, RuntimeError> {
        match self {
            Self::Md(plan) => evidence_access::storage_pools::mdraid_array_fingerprint(plan)
                .map_err(super::validation::md_error),
            Self::Lvm(plan) => evidence_access::storage_pools::lvm_volume_fingerprint(plan)
                .map_err(super::validation::native_error),
            Self::Btrfs(plan) => plan.fingerprint().map_err(super::validation::native_error),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativePlanReference {
    pub fingerprint: String,
    pub parents: Vec<NativeInputBinding>,
    pub plan: NativeStoragePlan,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum NativeObservationKind {
    Probe,
    Collection,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeObservationResult {
    pub kind: NativeObservationKind,
    pub capture: SourceCaptureRef,
    pub inputs: Vec<NativeInputBinding>,
    pub probe: serde_json::Value,
    pub observations: Vec<NativeObservation>,
    pub plans: Vec<NativePlanReference>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NativeCatalogPublication {
    pub source_id: String,
    pub attempt_id: String,
    pub input_fingerprint: String,
    pub source_db_rel_path: String,
    pub catalog_digest: String,
    pub seal: String,
}

impl From<CatalogPublication> for NativeCatalogPublication {
    fn from(value: CatalogPublication) -> Self {
        Self {
            source_id: value.data_source_id.0,
            attempt_id: value.attempt_id,
            input_fingerprint: value.input_fingerprint,
            source_db_rel_path: value.source_db_rel_path,
            catalog_digest: value.catalog_digest,
            seal: value.seal,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DerivedPublicationResult {
    pub capture: SourceCaptureRef,
    pub platform: String,
    pub logical_size: u64,
    pub parents: Vec<NativeInputBinding>,
    pub version: StorageObjectVersion,
    pub publication: NativeCatalogPublication,
    pub manifest: persistence_source::store::SourceGenerationManifest,
    pub plan: NativePlanReference,
    pub namespace: Option<import_core::catalog::CatalogNamespaceLocator>,
}

impl NativeObservationResult {
    pub fn collection_snapshot(&self) -> Result<ImageCollectionCatalogSnapshot, RuntimeError> {
        let snapshot: ImageCollectionCatalogSnapshot =
            serde_json::from_value(self.probe["nativeCollection"].clone())?;
        if snapshot.observations.len() != self.inputs.len()
            || snapshot.probes.len() != self.inputs.len()
            || snapshot.sources.len() != self.inputs.len()
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(snapshot)
    }

    pub fn capture(&self) -> &SourceCaptureRef {
        &self.capture
    }

    pub fn validate_binding(
        &self,
        subject: &ActivitySubject,
        input_ids: &BTreeSet<String>,
        capabilities: &[CapabilityEntry],
    ) -> Result<(), RuntimeError> {
        super::validation::bindings(&self.inputs, input_ids)?;
        let valid_subject = match self.kind {
            NativeObservationKind::Probe => {
                self.inputs.len() == 1 && subject.source() == Some(&self.capture)
            }
            NativeObservationKind::Collection => {
                self.observations.is_empty()
                    && NativeInputBinding::matches_set(&self.inputs, subject)
            }
        };
        if !valid_subject
            || !self
                .inputs
                .iter()
                .any(|input| input.capture == self.capture)
        {
            return Err(RuntimeError::InvalidOutput);
        }
        for plan in &self.plans {
            if plan.fingerprint != plan.plan.fingerprint()?
                || plan
                    .parents
                    .iter()
                    .any(|parent| !self.inputs.contains(parent))
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        let scope = capabilities
            .first()
            .map_or("", |entry| entry.scope_id.as_str());
        let expected = super::output_capabilities(self, subject, scope)?;
        if capabilities != expected {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub fn validate_stored(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        for input in &self.inputs {
            super::validation::current_capture(connection, &input.capture)?;
            super::probe::observation_scope(connection, root, &input.capture)?.validate_full()?;
        }
        for plan in &self.plans {
            super::inputs::validate_plan_parents(connection, plan)?;
        }
        if self.kind == NativeObservationKind::Probe {
            super::probe_execution::validate_input_result(self, connection, root)?;
        }
        evidence_core::reader::check_read_control(cancel, None)?;
        Ok(())
    }
}

impl DerivedPublicationResult {
    pub fn capture(&self) -> &SourceCaptureRef {
        &self.capture
    }

    pub fn validate_binding(
        &self,
        subject: &ActivitySubject,
        input_ids: &BTreeSet<String>,
        capabilities: &[CapabilityEntry],
    ) -> Result<(), RuntimeError> {
        if !NativeInputBinding::matches_set(&self.parents, subject)
            || self.parents != self.plan.parents
            || self.publication.source_id != self.capture.source.source_id
            || self.version.mapping_digest != self.plan.fingerprint
            || self.plan.fingerprint != self.plan.plan.fingerprint()?
        {
            return Err(RuntimeError::InvalidOutput);
        }
        super::validation::bindings(&self.parents, input_ids)?;
        let scope = capabilities
            .first()
            .ok_or(RuntimeError::InvalidOutput)?
            .scope_id
            .as_str();
        if capabilities != super::materialization_capabilities::expected_capabilities(self, scope)?
        {
            return Err(RuntimeError::InvalidOutput);
        }
        Ok(())
    }

    pub fn validate_stored(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        root: &Path,
        cancel: &AtomicBool,
    ) -> Result<(), RuntimeError> {
        super::materialization::validate_publication(self, connection, root, cancel)
    }
}
