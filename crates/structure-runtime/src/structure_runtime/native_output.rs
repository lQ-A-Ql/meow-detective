use super::{
    ActivityDefinition, ActivityOutput, ActivityProof, ExecutionContext, NativeActivityResult,
    RuntimeError,
};
use domain::structure::StructureAttemptRef;
use source_kernel::source_runtime::SnapshotAnalysisProof;
use source_kernel::source_runtime::SnapshotAnalysisSession;
use source_kernel::source_runtime::SourceReadScope;
use std::sync::Arc;

impl ExecutionContext<'_> {
    pub(super) fn snapshot_session(
        &self,
        activity: &ActivityDefinition,
        scope: SourceReadScope,
    ) -> Result<SnapshotAnalysisSession, RuntimeError> {
        SnapshotAnalysisSession::acquire_for_scope(
            scope,
            activity
                .subject
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            activity.work.input_capability_versions.clone(),
            StructureAttemptRef {
                attempt_id: self.owner.attempt_id.clone(),
                owner: self.owner.owner_id.clone(),
            },
            activity.work.adapter_id.clone(),
            activity.work.policy_version.clone(),
        )
        .map_err(super::proof_state::classify)
    }

    pub(super) fn native_snapshot(
        &self,
        activity: &ActivityDefinition,
        scope: SourceReadScope,
        native: NativeActivityResult,
    ) -> Result<ActivityOutput, RuntimeError> {
        let payload = native.payload()?;
        super::analysis::validate_output_budget(&payload, self.request.resource_policy.page_bytes)?;
        let proof = self
            .snapshot_session(activity, scope)?
            .seal(&payload)
            .map_err(super::proof_state::classify)?;
        native.into_output(activity, proof)
    }
}

impl NativeActivityResult {
    fn into_output(
        self,
        activity: &ActivityDefinition,
        proof: SnapshotAnalysisProof,
    ) -> Result<ActivityOutput, RuntimeError> {
        let scope = &activity.scope_id;
        let capabilities = match &self {
            Self::Catalog(result) => {
                super::native_catalog::catalog_capabilities(result, scope, &proof)?
            }
            Self::PublishedCatalog(result) => vec![result.capability(scope, &proof)?],
            Self::Observation(result) => {
                super::native_discovery::output_capabilities(result, &activity.subject, scope)?
            }
            Self::Derived(result) => super::native_discovery::derived_capabilities(result, scope)?,
            Self::Ceph(result) => super::native_ceph::output_capabilities(result, scope, &proof)?,
            Self::Namespace(result) => vec![result.capability(activity, &proof)?],
            Self::UnlockedCatalog(result) => vec![result.capability(scope, &proof)?],
        };
        let target_results = match &self {
            Self::Namespace(result) => vec![result.target_result(activity, &proof)?],
            _ => Vec::new(),
        };
        Ok(ActivityOutput {
            proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
            capabilities,
            target_results,
            analysis: None,
            native: Some(self),
            read_plan: None,
        })
    }
}
