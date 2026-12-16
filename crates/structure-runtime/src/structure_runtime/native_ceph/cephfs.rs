use std::{collections::BTreeSet, path::Path, sync::atomic::AtomicBool};

use ceph_reconstruction::ceph_reconstruction::CephFsPresenceAssessment;
use domain::structure::{CapabilityKind, EvidenceRequirement, StructureStage};
use serde::{Deserialize, Serialize};

use super::super::{
    frontier::BindingPrerequisite, native_discovery::NativeInputBinding, ActivityDefinition,
    ActivityOutput, ActivityProof, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutionContext, RuntimeError, StructureOperation,
};
use super::{NativeCephResult, NativeCephSourceEvidence};

pub(super) struct CephFsPresenceOperation {
    pub published: bool,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    input: NativeInputBinding,
    namespaces: Vec<NativeInputBinding>,
}

impl StructureOperation for CephFsPresenceOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        let mut descriptor = super::binding::descriptor(
            "native-cephfs",
            if self.published {
                "verify-published-cephfs-namespace"
            } else {
                "resolve-cephfs-namespace"
            },
            if self.published {
                super::NATIVE_CEPHFS_PUBLISHED_ROLE
            } else {
                super::NATIVE_CEPHFS_PRESENCE_ROLE
            },
            StructureStage::TargetPlanning,
        );
        if self.published {
            descriptor.input_kind = CapabilityKind::Namespace;
        }
        descriptor
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        let published_goal = self.published
            && matches!(
                context.request.version_selection,
                domain::structure::VersionSelection::Current
                    | domain::structure::VersionSelection::Exact { .. }
            )
            && context.request.goals.iter().any(|goal| {
                matches!(
                    goal,
                    domain::structure::StructureGoal::Inventory
                        | domain::structure::StructureGoal::Analyze
                        | domain::structure::StructureGoal::NamespaceQuery
                        | domain::structure::StructureGoal::RangeRead
                        | domain::structure::StructureGoal::DeepVerify
                        | domain::structure::StructureGoal::Export
                )
            });
        if !published_goal && !super::binding::needed(context) {
            return Ok(BindingDecision::NotMatched);
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(BindingDecision::NotMatched);
        };
        let input = NativeInputBinding {
            capture: capture.clone(),
            capability: context.changed.capability.clone(),
        };
        let mut namespaces = Vec::new();
        if !self.published {
            for entry in context.capabilities.matching(&BindingPrerequisite {
                scope_id: context.changed.scope_id.clone(),
                kind: CapabilityKind::Namespace,
                native_role: super::NATIVE_CEPHFS_PUBLISHED_ROLE.into(),
            })? {
                if let Some(capture) = context.source_capture_for_view(&entry.capability.view_id)? {
                    namespaces.push(NativeInputBinding {
                        capture: capture.clone(),
                        capability: entry.capability.clone(),
                    });
                }
            }
        }
        let inputs = std::iter::once(input.clone())
            .chain(namespaces.iter().cloned())
            .collect::<Vec<_>>();
        Ok(BindingDecision::Bound(vec![super::binding::definition(
            self.descriptor(),
            &context.changed.scope_id,
            &inputs,
            BTreeSet::new(),
            serde_json::to_value(Parameters { input, namespaces })
                .map_err(|_| RuntimeError::InvalidDefinition)?,
        )?]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let (namespace, presence) = if self.published {
            (parameters.input.clone(), None)
        } else {
            let presence = read_presence(&parameters.input, context)?;
            let namespace =
                select_namespace(&context.connection, &presence, &parameters.namespaces)?;
            (namespace, Some(presence))
        };
        let mut inputs = vec![parameters.input];
        if !inputs.contains(&namespace) {
            inputs.push(namespace.clone());
        }
        super::binding::validate_inputs(&inputs, activity, context)?;
        context.require_running_activity(&context.connection, activity)?;
        let evidence = super::evidence::query(
            &context.connection,
            context.case_root,
            &namespace.capture,
            context.cancel,
        )?
        .ok_or_else(|| super::errors::missing(EvidenceRequirement::NamespacePage))?;
        if let Some(presence) = &presence {
            require_presence(&evidence, presence, &context.connection, context.case_root)?;
        }
        super::binding::seal(
            activity,
            context,
            NativeCephResult::CephFs {
                inputs,
                evidence,
                presence,
            },
        )
    }
}

fn read_presence(
    input: &NativeInputBinding,
    context: &ExecutionContext<'_>,
) -> Result<CephFsPresenceAssessment, RuntimeError> {
    let proof = context
        .input_proofs
        .get(&input.capability.id)
        .ok_or(RuntimeError::InvalidDefinition)?;
    proof
        .validate()
        .map_err(super::super::proof_state::classify)?;
    let ActivityProof::Snapshot(proof) = proof.as_ref() else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let stored = persistence_source::analysis_results::read_analysis_result(
        context.case_root,
        &input.capture.source,
        &proof.receipt().id,
    )?;
    if stored.receipt != *proof.receipt() {
        return Err(RuntimeError::InvalidOutput);
    }
    let NativeCephResult::Discovery(discovery) =
        serde_json::from_value(stored.output).map_err(|_| RuntimeError::InvalidOutput)?
    else {
        return Err(RuntimeError::InvalidOutput);
    };
    Ok(discovery.presence)
}

fn select_namespace(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    presence: &CephFsPresenceAssessment,
    namespaces: &[NativeInputBinding],
) -> Result<NativeInputBinding, RuntimeError> {
    let repository =
        persistence_sqlite::repositories::ceph_fs_lineage_repo::CephFsDerivedLineageRepo::new(
            connection,
        );
    let mut selected = Vec::new();
    for input in namespaces {
        let Some(lineage) = repository.find_by_data_source(&input.capture.source.source_id)? else {
            continue;
        };
        if presence.cluster_identity.as_deref() == Some(lineage.lineage.cluster_identity.as_str())
            && presence.filesystems.iter().any(|filesystem| {
                i64::try_from(filesystem.filesystem_id).ok() == Some(lineage.lineage.filesystem_id)
            })
        {
            selected.push(input);
        }
    }
    match selected.as_slice() {
        [input] => Ok((*input).clone()),
        [] => Err(super::errors::missing(
            EvidenceRequirement::NativeVersionWitness,
        )),
        _ => Err(super::errors::changed()),
    }
}

pub(super) fn validate_stored(
    evidence: &NativeCephSourceEvidence,
    presence: Option<&CephFsPresenceAssessment>,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
    cancel: &AtomicBool,
) -> Result<(), RuntimeError> {
    if evidence.source_kind != domain::DataSourceKind::CephFs || evidence.namespace.is_none() {
        return Err(RuntimeError::InvalidOutput);
    }
    if super::evidence::query(connection, root, &evidence.capture, cancel)?.as_ref()
        != Some(evidence)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    if let Some(presence) = presence {
        require_presence(evidence, presence, connection, root)?;
    }
    Ok(())
}

fn require_presence(
    evidence: &NativeCephSourceEvidence,
    presence: &CephFsPresenceAssessment,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &Path,
) -> Result<(), RuntimeError> {
    let id = domain::DataSourceId(evidence.capture.source.source_id.clone());
    let control =
        persistence_source::control::open_registered_source_db_read_only(connection, root, &id)?;
    let source = persistence_source::repositories::datasource_repo::DataSourceRepo::new(&control)
        .find_by_case(&domain::CaseId(evidence.capture.source.case_id.clone()))?
        .into_iter()
        .find(|source| source.id == id)
        .ok_or(RuntimeError::InvalidOutput)?;
    ceph_reconstruction::ceph_reconstruction::verify_cephfs_published_source_for_presence(
        connection, root, &source, presence,
    )
    .map_err(super::errors::cephfs)?;
    Ok(())
}
