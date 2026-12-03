use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityKind, OrderingRequirement,
    StructureStage, WorkIdentity,
};

use super::super::{
    frontier::BindingPrerequisite, ActivityDefinition, BindingContext, ExecutableDescriptor,
    RuntimeError,
};
use super::{NativeInputBinding, NativeState, PreparedInput};

pub(super) fn definition(
    descriptor: ExecutableDescriptor,
    subject: ActivitySubject,
    scope: &str,
    inputs: &[NativeInputBinding],
    dependencies: BTreeSet<String>,
    parameters: serde_json::Value,
) -> Result<ActivityDefinition, RuntimeError> {
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: descriptor.operation_id,
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            goal_id: "native-storage-discovery".into(),
            input_capability_versions: inputs
                .iter()
                .map(|input| input.capability.id.clone())
                .collect(),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest("native-input-bindings-v1", inputs)?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &scope)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: super::NATIVE_ADAPTER_VERSION.into(),
        },
        subject,
        stage: descriptor.stage,
        scope_id: scope.into(),
        required_capabilities: inputs.iter().map(|input| input.capability.kind).collect(),
        requested_coverage: None,
        dependencies,
        parameters,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn groups(
    context: &BindingContext<'_>,
    state: &NativeState,
) -> Result<Vec<(String, Vec<PreparedInput>)>, RuntimeError> {
    let prepared = inputs_in_collection(context, state)?;
    let mut result = Vec::new();
    let all_probed = collection_is_probed(context, state)?;
    let all_groups = prepared
        .iter()
        .flat_map(|input| input.groups.iter().cloned())
        .collect::<BTreeSet<_>>();
    for group in &all_groups {
        if group.starts_with("lvm:") {
            continue;
        }
        let selected = prepared
            .iter()
            .filter(|input| input.groups.contains(group))
            .cloned()
            .collect::<Vec<_>>();
        let minimum = selected
            .iter()
            .filter_map(|input| input.group_minimums.get(group))
            .copied()
            .max()
            .unwrap_or(1);
        if selected.len() < minimum && !all_probed {
            continue;
        }
        result.push((group.clone(), selected));
    }
    let mut groups = std::collections::BTreeMap::<String, BTreeSet<String>>::new();
    for input in &prepared {
        for (id, members) in &input.lvm_groups {
            groups
                .entry(id.clone())
                .or_default()
                .extend(members.iter().cloned());
        }
    }
    for (id, members) in groups {
        let selected = prepared
            .iter()
            .filter(|input| !input.lvm_members.is_disjoint(&members))
            .cloned()
            .collect::<Vec<_>>();
        let observed = selected
            .iter()
            .flat_map(|input| input.lvm_members.iter().cloned())
            .collect::<BTreeSet<_>>();
        if members.is_subset(&observed) {
            result.push((id, selected));
        }
    }
    Ok(result)
}

fn collection_is_probed(
    context: &BindingContext<'_>,
    state: &NativeState,
) -> Result<bool, RuntimeError> {
    let changed = state
        .inputs
        .get(&context.changed.capability.id)
        .ok_or(RuntimeError::InvalidDefinition)?;
    let connection = persistence_sqlite::open_existing_case_read_only(&changed.case_database)?;
    let probed_views = context
        .capabilities
        .matching(&BindingPrerequisite {
            scope_id: context.changed.scope_id.clone(),
            kind: CapabilityKind::MemberMetadata,
            native_role: "native-probed-source".into(),
        })?
        .into_iter()
        .map(|entry| entry.capability.view_id.clone())
        .collect::<BTreeSet<_>>();
    for kind in [CapabilityKind::AcquiredBytes, CapabilityKind::BlockRange] {
        for entry in context.capabilities.matching(&BindingPrerequisite {
            scope_id: context.changed.scope_id.clone(),
            kind,
            native_role: super::NATIVE_SOURCE_ROLE.into(),
        })? {
            if probed_views.contains(&entry.capability.view_id) {
                continue;
            }
            let capture = context
                .source_capture_for_view(&entry.capability.view_id)?
                .ok_or(RuntimeError::InvalidDefinition)?;
            if super::collection_scope::import_set(&connection, capture)? == changed.import_set_id {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn inputs_in_collection(
    context: &BindingContext<'_>,
    state: &NativeState,
) -> Result<Vec<PreparedInput>, RuntimeError> {
    let changed = state
        .inputs
        .get(&context.changed.capability.id)
        .ok_or(RuntimeError::InvalidDefinition)?;
    let mut prepared = Vec::new();
    for entry in context.capabilities.matching(&BindingPrerequisite {
        scope_id: context.changed.scope_id.clone(),
        kind: CapabilityKind::MemberMetadata,
        native_role: super::STORAGE_MEMBER_ROLE.into(),
    })? {
        let input = state
            .inputs
            .get(&entry.capability.id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        let capture = &input.binding.capture;
        let key = domain::structure::canonical_identity("source-capture-v1", capture)?;
        if capture.source.case_id != context.request.case_id
            || context.admitted_captures.get(&key) != Some(capture)
            || input.scope_id != context.changed.scope_id
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        if input.import_set_id == changed.import_set_id {
            prepared.push(input.clone());
        }
    }
    Ok(prepared)
}

pub(super) fn descriptor(
    kind: CapabilityKind,
    operation: &str,
    role: &str,
    stage: StructureStage,
) -> ExecutableDescriptor {
    ExecutableDescriptor {
        adapter_id: if operation == "probe-native-source" {
            format!(
                "native-probe-{}",
                match kind {
                    CapabilityKind::AcquiredBytes => "physical",
                    _ => "derived",
                }
            )
        } else {
            "native-materialize".into()
        },
        adapter_version: super::NATIVE_ADAPTER_VERSION.into(),
        operation_id: operation.into(),
        stage,
        input_kind: kind,
        input_role: role.into(),
    }
}

pub(super) fn needs_discovery(context: &BindingContext<'_>) -> bool {
    matches!(
        context.request.version_selection,
        domain::structure::VersionSelection::Current
    ) && context.request.goals.iter().any(|goal| {
        matches!(
            goal,
            domain::structure::StructureGoal::Inventory
                | domain::structure::StructureGoal::Analyze
                | domain::structure::StructureGoal::NamespaceQuery
        )
    })
}
