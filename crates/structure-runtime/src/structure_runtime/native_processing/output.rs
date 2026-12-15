use std::{collections::BTreeSet, sync::Arc};

use domain::{
    structure::{canonical_identity, CapabilityIntegrity, CapabilityKind, CapabilityRef},
    DataSourcePlatform,
};
use import_core::native_processing_service::NativeProcessingKind;
use persistence_source::analysis_results::AnalysisResultRef;
use source_kernel::source_runtime::snapshot_analysis::SnapshotAnalysisProof;

use super::{
    super::{
        frontier::CapabilityEntry, ActivityDefinition, ActivityOutput, ActivityProof,
        LayerAnalysisResult, RuntimeError,
    },
    binding::Parameters,
};

pub(super) fn build(
    kind: NativeProcessingKind,
    activity: &ActivityDefinition,
    parameters: Parameters,
    platform: DataSourcePlatform,
    details: serde_json::Value,
    proof: SnapshotAnalysisProof,
    storage: AnalysisResultRef,
) -> Result<ActivityOutput, RuntimeError> {
    let roles = output_roles(kind, platform, &parameters)?;
    let capability = CapabilityRef::new(
        activity
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidOutput)?,
        parameters.input.view_id,
        CapabilityKind::Namespace,
        parameters.capture.source.revision,
        CapabilityIntegrity::NativeVerified {
            verifier_id: activity.work.adapter_id.clone(),
            witness_sha256: proof.receipt().output_sha256.clone(),
        },
        parameters.input.coverage,
    )
    .map_err(|_| RuntimeError::InvalidOutput)?;
    let analysis = LayerAnalysisResult {
        profile_id: activity.work.adapter_id.clone(),
        source_revision: parameters.capture.source,
        details,
        receipt: proof.receipt().clone(),
        storage,
    };
    Ok(ActivityOutput {
        proof: Arc::new(ActivityProof::Snapshot(Box::new(proof))),
        capabilities: vec![CapabilityEntry {
            capability,
            scope_id: activity.scope_id.clone(),
            native_roles: roles,
        }],
        target_results: vec![],
        analysis: Some(analysis),
        native: None,
        read_plan: None,
    })
}

fn output_roles(
    kind: NativeProcessingKind,
    platform: DataSourcePlatform,
    parameters: &Parameters,
) -> Result<BTreeSet<String>, RuntimeError> {
    let mut roles = BTreeSet::from([
        format!("native-processing-{}", kind.as_str()),
        format!("native-platform-{}", platform.as_storage_str()),
    ]);
    let capture_role = canonical_identity("registered-derived-capture-v1", &parameters.capture)?;
    if parameters.native_roles.contains(&capture_role) {
        roles.insert(capture_role);
    }
    if kind == NativeProcessingKind::Platform {
        roles.insert("native-processing-graph-input".into());
    }
    if kind == NativeProcessingKind::Graph {
        let next = if platform == DataSourcePlatform::Unknown {
            "native-processing-timeline-input"
        } else {
            "native-processing-analysis-input"
        };
        roles.insert(next.into());
    }
    if matches!(
        kind,
        NativeProcessingKind::Artifacts | NativeProcessingKind::Android
    ) {
        roles.insert("native-processing-timeline-input".into());
    }
    if kind == NativeProcessingKind::Timeline {
        roles.insert("native-processing-search-input".into());
    }
    Ok(roles)
}
