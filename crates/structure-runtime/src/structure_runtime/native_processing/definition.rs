use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityKind, OrderingRequirement, WorkIdentity,
};
use domain::DataSourcePlatform;
use import_core::native_processing_service::NativeProcessingKind;

use super::{
    super::{ActivityDefinition, RuntimeError},
    binding::{matches_request, validate_input, Parameters, ProcessingOperation},
    NativeProcessingSelection,
};

pub(super) fn build(
    operation: &ProcessingOperation,
    scope_id: &str,
    parameters: Parameters,
    search_dependency: Option<String>,
) -> Result<ActivityDefinition, RuntimeError> {
    let dependencies = match (operation.selection, operation.kind) {
        (NativeProcessingSelection::All, NativeProcessingKind::Search) => {
            let platform = operation.platform(&parameters.capture, &parameters.native_roles)?;
            match platform {
                DataSourcePlatform::Windows | DataSourcePlatform::Linux => {
                    let mut dependency_parameters = parameters.clone();
                    dependency_parameters.plugin_policy =
                        Some(operation.read_runtime.plugin_policy_identity(platform));
                    std::collections::BTreeSet::from([definition_key(
                        operation,
                        NativeProcessingKind::Artifacts,
                        scope_id,
                        dependency_parameters,
                    )?])
                }
                DataSourcePlatform::Android => std::collections::BTreeSet::from([definition_key(
                    operation,
                    NativeProcessingKind::Android,
                    scope_id,
                    parameters.clone(),
                )?]),
                DataSourcePlatform::Unknown => std::collections::BTreeSet::new(),
            }
        }
        (NativeProcessingSelection::All, NativeProcessingKind::Timeline) => search_dependency
            .map(|key| std::collections::BTreeSet::from([key]))
            .ok_or(RuntimeError::MissingDependency)?,
        _ => std::collections::BTreeSet::new(),
    };
    build_for(
        operation,
        operation.kind,
        scope_id,
        parameters,
        dependencies,
    )
}

fn definition_key(
    operation: &ProcessingOperation,
    kind: NativeProcessingKind,
    scope_id: &str,
    parameters: Parameters,
) -> Result<String, RuntimeError> {
    let definition = build_for(
        operation,
        kind,
        scope_id,
        parameters,
        std::collections::BTreeSet::new(),
    )?;
    definition.key()
}

fn build_for(
    operation: &ProcessingOperation,
    kind: NativeProcessingKind,
    scope_id: &str,
    parameters: Parameters,
    dependencies: std::collections::BTreeSet<String>,
) -> Result<ActivityDefinition, RuntimeError> {
    validate_input(&parameters.capture, &parameters.input)?;
    let subject = ActivitySubject::Source {
        capture: parameters.capture.clone(),
    };
    let descriptor = operation.descriptor_for(kind);
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: descriptor.operation_id,
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            goal_id: kind.as_str().into(),
            input_capability_versions: BTreeSet::from([parameters.input.id.clone()]),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest(
                "native-processing-input-v1",
                &(
                    &parameters.input,
                    &parameters.settings,
                    &parameters.plugin_policy,
                ),
            )?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: parameters
                .plugin_policy
                .as_ref()
                .map(|identity| format!("{}:{identity}", kind.producer_policy()))
                .unwrap_or_else(|| kind.producer_policy().into()),
        },
        stage: descriptor.stage,
        subject,
        scope_id: scope_id.into(),
        required_capabilities: BTreeSet::from([CapabilityKind::Namespace]),
        requested_coverage: None,
        dependencies,
        parameters: serde_json::to_value(parameters)
            .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn parameters(
    operation: &ProcessingOperation,
    activity: &ActivityDefinition,
    context: &super::super::ExecutionContext<'_>,
) -> Result<Parameters, RuntimeError> {
    let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let platform = operation.platform(&parameters.capture, &parameters.native_roles)?;
    let expected_plugins = matches!(
        operation.kind,
        import_core::native_processing_service::NativeProcessingKind::Artifacts
            | import_core::native_processing_service::NativeProcessingKind::Plugins
    )
    .then(|| operation.read_runtime.plugin_policy_identity(platform));
    if !matches_request(context.request, &parameters.input.view_id)
        || parameters.capture.source.case_id != context.request.case_id
        || parameters.settings
            != operation.settings(&parameters.capture, &context.request.resource_policy)?
        || parameters.plugin_policy != expected_plugins
        || *activity
            != build_for(
                operation,
                operation.kind,
                &activity.scope_id,
                parameters.clone(),
                activity.dependencies.clone(),
            )?
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    if let Some(proof) = context.input_proofs.get(&parameters.input.id) {
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        if proof.source_revision() != &parameters.capture.source {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    Ok(parameters)
}
