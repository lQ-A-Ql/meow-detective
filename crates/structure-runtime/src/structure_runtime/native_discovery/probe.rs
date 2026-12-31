use evidence_access::storage_pools as pools;
use evidence_access::structure_access as inspection;
use std::{
    collections::BTreeSet,
    sync::{Arc, Mutex},
};

use domain::structure::{
    canonical_blake3, ActivitySubject, CapabilityIntegrity, CapabilityKind, CapabilityRef,
    NativeVersion, SourceCaptureRef, StructureStage,
};
use evidence_access::datasource_service::{
    FrozenCollectionSource, NativeCollectionProbe, ProbedCollectionSource,
};
use persistence_sqlite::repositories::DataSourceRepo;
use serde::{Deserialize, Serialize};

use super::super::{
    frontier::CapabilityEntry, ActivityDefinition, ActivityOutput, BindingContext, BindingDecision,
    ExecutableDescriptor, ExecutionContext, NativeActivityResult, RuntimeError, StructureOperation,
};
use super::{NativeInputBinding, NativeObservationResult, NativeState, PreparedInput};

pub(super) struct ProbeOperation {
    pub kind: CapabilityKind,
    pub state: Arc<Mutex<NativeState>>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Parameters {
    pub input: NativeInputBinding,
}

pub fn native_source_seed(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    capture: &SourceCaptureRef,
    scope_id: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    let sources = DataSourceRepo::new(connection);
    let id = domain::DataSourceId(capture.source.source_id.clone());
    let kind = sources.source_kind(&id)?;
    if kind == domain::DataSourceKind::NestedRange {
        let mut entry =
            super::source_seed::catalog_source_seed(connection, capture, scope_id, &kind)?;
        if sources
            .find_storage(&id)?
            .is_some_and(|stored| stored.import_state == "ready")
        {
            entry.native_roles = BTreeSet::from([super::NATIVE_SOURCE_ROLE.into()]);
        }
        return Ok(entry);
    }
    if !matches!(
        kind,
        domain::DataSourceKind::Raw
            | domain::DataSourceKind::E01
            | domain::DataSourceKind::MdRaid
            | domain::DataSourceKind::LvmLogicalVolume
            | domain::DataSourceKind::CephRbd
    ) {
        return super::source_seed::catalog_source_seed(connection, capture, scope_id, &kind);
    }
    let mut entry = super::super::registered_source_seed(connection, capture, scope_id)?;
    entry.native_roles.insert(super::NATIVE_SOURCE_ROLE.into());
    Ok(entry)
}

impl StructureOperation for ProbeOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        super::binding::descriptor(
            self.kind,
            "probe-native-source",
            super::NATIVE_SOURCE_ROLE,
            StructureStage::BoundedDiscovery,
        )
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !super::binding::needs_discovery(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let capture = context
            .source_capture_for_view(&context.changed.capability.view_id)?
            .ok_or(RuntimeError::InvalidDefinition)?
            .clone();
        let parameters = Parameters {
            input: NativeInputBinding {
                capture: capture.clone(),
                capability: context.changed.capability.clone(),
            },
        };
        let inputs = std::slice::from_ref(&parameters.input);
        let definition = super::binding::definition(
            self.descriptor(),
            ActivitySubject::Source { capture },
            &context.changed.scope_id,
            inputs,
            BTreeSet::new(),
            serde_json::to_value(&parameters)?,
            canonical_blake3("native-input-bindings-v1", inputs)?,
        )?;
        Ok(BindingDecision::Bound(vec![definition]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        super::probe_execution::execute(self, activity, context)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        let Some(NativeActivityResult::Observation(result)) = &output.native else {
            return Err(RuntimeError::InvalidOutput);
        };
        let manifest = result.probe["collectionInputIdentityBlake3"]
            .as_str()
            .ok_or(RuntimeError::InvalidOutput)?;
        let kind = DataSourceRepo::new(&context.connection).source_kind(&domain::DataSourceId(
            result.capture.source.source_id.clone(),
        ))?;
        let frozen = super::probe_execution::open_input(context, &result.capture, kind, None)?;
        if frozen
            .identity_blake3()
            .map_err(super::validation::collection_error)?
            != manifest
            || serde_json::to_value(frozen.identity()).map_err(|_| RuntimeError::InvalidOutput)?
                != result.probe["collectionInput"]
        {
            return Err(RuntimeError::InvalidOutput);
        }
        self.store(activity, output, frozen, None)
    }
}

impl ProbeOperation {
    pub(super) fn store(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        frozen: FrozenCollectionSource,
        probed: Option<ProbedCollectionSource>,
    ) -> Result<(), RuntimeError> {
        let Some(NativeActivityResult::Observation(result)) = &output.native else {
            return Err(RuntimeError::InvalidOutput);
        };
        let member = output
            .capabilities
            .iter()
            .find(|entry| entry.capability.kind == CapabilityKind::MemberMetadata)
            .ok_or(RuntimeError::InvalidOutput)?;
        self.state
            .lock()
            .map_err(|_| super::state_error())?
            .inputs
            .insert(
                member.capability.id.clone(),
                Arc::new(PreparedInput {
                    binding: NativeInputBinding {
                        capture: result.capture.clone(),
                        capability: member.capability.clone(),
                    },
                    frozen,
                    probed,
                    scope_id: activity.scope_id.clone(),
                    producer: activity.key()?,
                    groups: result_groups(result)?,
                    lvm_members: BTreeSet::deserialize(&result.probe["lvmMembers"])
                        .map_err(|_| RuntimeError::InvalidOutput)?,
                    lvm_groups: std::collections::BTreeMap::deserialize(&result.probe["lvmGroups"])
                        .map_err(|_| RuntimeError::InvalidOutput)?,
                }),
            );
        Ok(())
    }
}

pub(super) fn observation_scope(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    capture: &SourceCaptureRef,
) -> Result<source_kernel::source_runtime::SourceReadScope, RuntimeError> {
    inspection::acquire_registered_scope(connection, root, &capture.source)
        .map_err(super::validation::access_error)
}

pub(super) fn expected_capabilities(
    result: &NativeObservationResult,
    subject: &ActivitySubject,
    scope_id: &str,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let input = &result.inputs[0].capability;
    let groups = result_groups(result)?;
    let verifier = match input.kind {
        CapabilityKind::AcquiredBytes => "native-probe-physical",
        CapabilityKind::BlockRange => "native-probe-derived",
        _ => return Err(RuntimeError::InvalidOutput),
    };
    let integrity = CapabilityIntegrity::NativeVerified {
        verifier_id: verifier.into(),
        witness_digest: canonical_blake3("native-source-observation-v1", result)?,
    };
    let mut roles = BTreeSet::from(["native-probed-source".into()]);
    if result.probe["publishedInventory"].is_string() {
        roles.insert(super::super::native_ceph::NATIVE_CEPH_PUBLISHED_ROLE.into());
    }
    let lvm_members = result.probe["lvmMembers"]
        .as_array()
        .ok_or(RuntimeError::InvalidOutput)?;
    if !groups.is_empty() || !lvm_members.is_empty() {
        roles.insert(super::STORAGE_MEMBER_ROLE.into());
    }
    let identity = subject
        .identity()
        .map_err(|_| RuntimeError::InvalidOutput)?;
    let entry = |kind, native_roles| {
        let capability = CapabilityRef::new(
            identity.clone(),
            input.view_id.clone(),
            kind,
            result.capture.source.revision,
            integrity.clone(),
            input.coverage.clone(),
        )
        .map_err(|_| RuntimeError::InvalidOutput)?;
        Ok::<_, RuntimeError>(CapabilityEntry {
            capability,
            scope_id: scope_id.into(),
            native_roles,
        })
    };
    let mut entries = vec![entry(CapabilityKind::MemberMetadata, roles)?];
    if result.probe["catalogCandidate"] == true && result.probe["catalogRegistered"] != true {
        let role = match result.probe["catalogContent"].as_str() {
            Some("bluestore_metadata") => super::BLUESTORE_CANDIDATE_ROLE,
            Some("filesystem") => super::FILESYSTEM_CANDIDATE_ROLE,
            _ => return Err(RuntimeError::InvalidOutput),
        };
        entries.push(entry(input.kind, BTreeSet::from([role.into()]))?);
    }
    Ok(entries)
}

fn result_groups(result: &NativeObservationResult) -> Result<BTreeSet<String>, RuntimeError> {
    let devices: Vec<(u64, pools::BtrfsDeviceIdentity)> =
        Vec::deserialize(&result.probe["btrfsDevices"]).map_err(|_| RuntimeError::InvalidOutput)?;
    let mut groups = BTreeSet::new();
    for observation in &result.observations {
        if let NativeVersion::Md { .. } = &observation.version {
            if let Some(array) = observation
                .native_identity
                .strip_prefix("md:")
                .and_then(|value| value.split(':').next())
            {
                groups.insert(format!("md:{array}"));
            }
        }
    }
    for (_, device) in devices {
        if device.device_count > 1 {
            groups.insert(format!("btrfs:{}", device.fsid));
        }
    }
    Ok(groups)
}

pub(super) fn project_probe(native: &NativeCollectionProbe) -> serde_json::Value {
    let probe = &native.probe;
    let bluestore = probe.is_exclusively_bluestore_probe();
    serde_json::json!({
        "catalogCandidate": bluestore || probe.candidates.iter().any(|candidate| {
            candidate.kind != evidence_access::datasource_service::ImageFilesystemKind::LvmPool
                && !native.btrfs_devices.iter().any(|(offset, device)| *offset == candidate.offset && device.device_count > 1)
        }),
        "nativeProbe": probe,
        "catalogContent": if bluestore { "bluestore_metadata" } else { "filesystem" },
        "btrfsDevices": native.btrfs_devices,
        "lvmMembers": native.lvm_members,
        "lvmGroups": native.lvm_groups,
    })
}
