use std::{collections::BTreeSet, sync::Arc};

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityKind, OrderingRequirement,
    SourceCaptureRef, StructureAttemptRef, StructureStage, WorkIdentity,
};
use persistence_sqlite::repositories::source_revision_repo::SourceRevisionRepo;
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisSession;

use super::{
    native_discovery::NativeInputBinding, ActivityDefinition, ActivityOutput, ActivityProof,
    BindingContext, BindingDecision, ExecutableDescriptor, ExecutableRegistry, ExecutionContext,
    LayerAnalysisResult, RuntimeError, StructureOperation,
};

pub const NATIVE_TOPOLOGY_ADAPTER: &str = "native-topology";
const VERSION: &str = "native-topology/1";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Parameters {
    input: NativeInputBinding,
}

struct TopologyOperation {
    kind: CapabilityKind,
}

pub fn register_native_topology(registry: &mut ExecutableRegistry) -> Result<(), RuntimeError> {
    for kind in [CapabilityKind::Namespace, CapabilityKind::MemberMetadata] {
        registry.register(Box::new(TopologyOperation { kind }))?;
    }
    Ok(())
}

impl StructureOperation for TopologyOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        let (operation, role) = match self.kind {
            CapabilityKind::Namespace => (
                "project-source-topology",
                super::native_catalog::NATIVE_CATALOG_NAMESPACE_ROLE,
            ),
            CapabilityKind::MemberMetadata => (
                "project-metadata-topology",
                super::native_ceph::NATIVE_CEPH_SOURCE_ROLE,
            ),
            _ => unreachable!("topology input kinds are registered explicitly"),
        };
        ExecutableDescriptor {
            adapter_id: NATIVE_TOPOLOGY_ADAPTER.into(),
            adapter_version: VERSION.into(),
            operation_id: operation.into(),
            stage: StructureStage::InvestigationAnalysis,
            input_kind: self.kind,
            input_role: role.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !context.request.targets.is_empty()
            || (self.kind == CapabilityKind::Namespace
                && !context
                    .changed
                    .native_roles
                    .contains("native-platform-linux"))
        {
            return Ok(BindingDecision::NotMatched);
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(BindingDecision::NotMatched);
        };
        Ok(BindingDecision::Bound(vec![definition(
            self.descriptor(),
            &context.changed.scope_id,
            NativeInputBinding {
                capture: capture.clone(),
                capability: context.changed.capability.clone(),
            },
        )?]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if definition(
            self.descriptor(),
            &activity.scope_id,
            parameters.input.clone(),
        )? != *activity
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        let capture = &parameters.input.capture;
        let input = context
            .input_proofs
            .get(&parameters.input.capability.id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        input.validate().map_err(super::proof_state::classify)?;
        if input.source_revision() != &capture.source
            || parameters.input.capability.kind != self.kind
            || parameters.input.capability.revision != capture.source.revision
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        context.require_running_activity(context.connection, activity)?;
        let session = SnapshotAnalysisSession::acquire(
            context.case_root,
            &capture.source,
            activity
                .subject
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            activity.work.input_capability_versions.clone(),
            StructureAttemptRef {
                attempt_id: context.owner.attempt_id.clone(),
                owner: context.owner.owner_id.clone(),
            },
            NATIVE_TOPOLOGY_ADAPTER.into(),
            VERSION.into(),
        )
        .map_err(super::proof_state::classify)?;
        let (projection, member_index) = projection_scope(context, capture)?;
        let source = source_kernel::source_db::open_registered_source_db_read_only(
            context.connection,
            context.case_root,
            &domain::DataSourceId(capture.source.source_id.clone()),
        )
        .map_err(super::native_catalog::catalog_database_error)?;
        let facts = source_reconstruction::cluster_service::observe_source_topology(
            &source,
            capture,
            &projection,
            member_index,
        )
        .map_err(topology_error)?;
        let details = serde_json::to_value(facts).map_err(|_| RuntimeError::InvalidOutput)?;
        super::analysis::validate_output_budget(
            &details,
            context.request.resource_policy.page_bytes,
        )?;
        let proof = session
            .seal(&details)
            .map_err(super::proof_state::classify)?;
        let storage = persistence_source::analysis_results::write_analysis_result(
            context.case_root,
            proof.receipt(),
            &details,
        )?;
        Ok(ActivityOutput {
            analysis: Some(LayerAnalysisResult {
                profile_id: NATIVE_TOPOLOGY_ADAPTER.into(),
                source_revision: capture.source.clone(),
                details,
                receipt: proof.receipt().clone(),
                storage,
            }),
            proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
            capabilities: vec![],
            target_results: vec![],
            native: None,
            read_plan: None,
        })
    }
}

fn definition(
    descriptor: ExecutableDescriptor,
    scope: &str,
    input: NativeInputBinding,
) -> Result<ActivityDefinition, RuntimeError> {
    let subject = ActivitySubject::Source {
        capture: input.capture.clone(),
    };
    Ok(ActivityDefinition {
        work: WorkIdentity {
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            operation_id: descriptor.operation_id,
            goal_id: "topology".into(),
            input_capability_versions: BTreeSet::from([input.capability.id.clone()]),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest("topology-input-v1", &input)?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &scope)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: VERSION.into(),
        },
        stage: descriptor.stage,
        subject,
        scope_id: scope.into(),
        required_capabilities: BTreeSet::from([input.capability.kind]),
        requested_coverage: None,
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(Parameters { input })
            .map_err(|_| RuntimeError::InvalidDefinition)?,
    })
}

fn projection_scope(
    context: &ExecutionContext<'_>,
    capture: &SourceCaptureRef,
) -> Result<(String, u32), RuntimeError> {
    let mut statement = context.connection.prepare(
        "SELECT member.import_set_id,member.member_index FROM linux_import_set_members AS member
         JOIN linux_import_sets AS import_set ON import_set.id=member.import_set_id
         WHERE member.data_source_id=?1 AND import_set.case_id=?2",
    ).map_err(persistence_sqlite::DbError::from)?;
    let revisions = SourceRevisionRepo::new(context.connection)
        .dependency_revisions(&capture.source)
        .map_err(super::native_catalog::catalog_database_error)?;
    let mut selected: Option<(String, u32)> = None;
    for source in &revisions {
        let members = statement
            .query_map(rusqlite::params![source.source_id, source.case_id], |row| {
                Ok((row.get(0)?, row.get(1)?))
            })
            .map_err(persistence_sqlite::DbError::from)?;
        for member in members {
            let (projection, index): (String, u32) =
                member.map_err(persistence_sqlite::DbError::from)?;
            match &mut selected {
                Some((existing, member_index)) if existing == &projection => {
                    *member_index = (*member_index).min(index);
                }
                Some(_) => {
                    return Err(RuntimeError::Target(
                        domain::structure::TargetFailure::Conflicted {
                            reason: domain::structure::ConflictReason::NativeVersion,
                        },
                    ));
                }
                None => selected = Some((projection, index)),
            }
        }
    }
    Ok(selected.unwrap_or_else(|| (capture.acquisition_id.0.clone(), 0)))
}

fn topology_error(
    error: source_reconstruction::cluster_service::ClusterServiceError,
) -> RuntimeError {
    use source_reconstruction::cluster_service::ClusterServiceError;
    match error {
        ClusterServiceError::Io(error) => super::proof_state::classify(error),
        ClusterServiceError::Db(error) => super::native_catalog::catalog_database_error(error),
        ClusterServiceError::KubernetesParser(
            source_reconstruction::cluster_service::KubernetesParserError::Limit {
                actual,
                max,
                ..
            },
        ) => RuntimeError::Target(domain::structure::TargetFailure::ResourceLimit {
            resource: domain::structure::ResourceKind::ActiveWork,
            required: actual as u64,
            limit: max as u64,
        }),
        ClusterServiceError::Cancelled => {
            RuntimeError::Target(domain::structure::TargetFailure::Cancelled {
                scope: domain::structure::CancellationScope::Target,
            })
        }
        error => RuntimeError::Io(std::io::Error::other(error)),
    }
}
