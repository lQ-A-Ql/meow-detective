use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ActivitySubject, CapabilityKind, CapabilityRef,
    NamespaceCoverage, NamespaceOrdering, NamespaceQuery, OrderingRequirement, SourceCaptureRef,
    StructureGoal, StructureRequest, TargetCoverage, TargetSelector, WorkIdentity,
};
use serde::{Deserialize, Serialize};
use source_kernel::source_runtime::FILE_NAMESPACE_ORDERING_ID;
use source_kernel::source_runtime::FILE_NAMESPACE_PROJECTION;

use super::{
    super::{frontier::CapabilityEntry, ActivityDefinition, RuntimeError},
    NATIVE_CATALOG_VERSION,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct NamespaceParameters {
    pub capture: SourceCaptureRef,
    pub input: CapabilityRef,
}

pub(super) fn definition(
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    input: &CapabilityEntry,
    target: TargetSelector,
) -> Result<ActivityDefinition, RuntimeError> {
    let TargetCoverage::Namespace(seed) = &input.capability.coverage else {
        return Err(RuntimeError::InvalidDefinition);
    };
    let (query, root) = query(capture, &target, request.resource_policy.page_rows)?;
    let coverage = NamespaceCoverage {
        manifest: None,
        context: seed.context.clone(),
        root_id: root
            .clone()
            .unwrap_or(super::capability::namespace_root_for(
                capture,
                &seed.context.version.native_value,
            )?),
        query_sha256: canonical_identity_digest(
            "file-namespace-query-v1",
            &(&query, root.as_deref(), request.resource_policy.page_bytes),
        )?,
        ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
        pages: vec![],
    };
    let subject = ActivitySubject::Target { selector: target };
    let definition = ActivityDefinition {
        work: WorkIdentity {
            adapter_id: "native-namespace".into(),
            adapter_version: NATIVE_CATALOG_VERSION.into(),
            operation_id: "traverse-native-namespace".into(),
            goal_id: canonical_identity("structure-goals-v1", &request.goals)?,
            input_capability_versions: BTreeSet::from([input.capability.id.clone()]),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest(
                "native-namespace-input-v1",
                &input.capability,
            )?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &input.scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: NATIVE_CATALOG_VERSION.into(),
        },
        stage: domain::structure::StructureStage::ReadVerification,
        required_capabilities: if matches!(subject.target(), Some(TargetSelector::File { .. }))
            || request.goals.contains(&StructureGoal::DeepVerify)
        {
            BTreeSet::from([CapabilityKind::Namespace, CapabilityKind::FileRange])
        } else {
            BTreeSet::from([CapabilityKind::Namespace])
        },
        subject,
        scope_id: input.scope_id.clone(),
        requested_coverage: Some(TargetCoverage::Namespace(coverage)),
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(NamespaceParameters {
            capture: capture.clone(),
            input: input.capability.clone(),
        })
        .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn query(
    capture: &SourceCaptureRef,
    target: &TargetSelector,
    page_rows: u32,
) -> Result<(NamespaceQuery, Option<String>), RuntimeError> {
    match target {
        TargetSelector::Namespace {
            namespace_snapshot,
            query,
            root_id,
            ..
        } => {
            let root = (root_id
                != &super::capability::namespace_root_for(capture, namespace_snapshot)?)
                .then(|| root_id.clone());
            Ok((query.clone(), root))
        }
        TargetSelector::File {
            file_entry_id,
            stream: None,
            ..
        } => Ok((
            NamespaceQuery {
                filters: BTreeSet::new(),
                fields: BTreeSet::from([FILE_NAMESPACE_PROJECTION.into()]),
                ordering: NamespaceOrdering::Native {
                    ordering_id: FILE_NAMESPACE_ORDERING_ID.into(),
                },
                page_size: page_rows.min(1),
                cursor: None,
            },
            Some(file_entry_id.0.clone()),
        )),
        _ => Err(RuntimeError::InvalidDefinition),
    }
}
