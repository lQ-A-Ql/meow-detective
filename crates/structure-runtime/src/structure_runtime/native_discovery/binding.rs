use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    canonical_blake3, ActivitySubject, CapabilityKind, OrderingRequirement, StructureStage,
    WorkIdentity,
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
    version_witness_blake3: String,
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
            selector_blake3: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_blake3,
            scope_witness_digest: canonical_blake3("binding-scope-v1", &scope)?,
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

pub(super) fn groups<'a>(
    context: &BindingContext<'_>,
    state: &'a NativeState,
) -> Result<BTreeMap<&'a str, Vec<&'a PreparedInput>>, RuntimeError> {
    let prepared = inputs_in_collection(context, state)?;
    let mut result = BTreeMap::<&str, Vec<&PreparedInput>>::new();
    let mut groups_by_pv = BTreeMap::<&str, BTreeSet<&str>>::new();
    for &input in &prepared {
        for (group, members) in &input.lvm_groups {
            for pv in members {
                groups_by_pv.entry(pv).or_default().insert(group);
            }
        }
    }
    // Keep capture order and include a source only once per VG even if it owns several PVs.
    for input in prepared {
        for group in &input.groups {
            result.entry(group).or_default().push(input);
        }
        let groups = input
            .lvm_members
            .iter()
            .filter_map(|pv| groups_by_pv.get(pv.as_str()))
            .flatten()
            .copied()
            .collect::<BTreeSet<_>>();
        for group in groups {
            result.entry(group).or_default().push(input);
        }
    }
    Ok(result)
}

pub(super) fn collection_is_probed(context: &BindingContext<'_>) -> Result<bool, RuntimeError> {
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
            if !probed_views.contains(&entry.capability.view_id) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}

fn inputs_in_collection<'a>(
    context: &BindingContext<'_>,
    state: &'a NativeState,
) -> Result<Vec<&'a PreparedInput>, RuntimeError> {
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
        prepared.push(input.as_ref());
    }
    prepared.sort_by(|left, right| {
        left.binding
            .capture
            .source
            .source_id
            .cmp(&right.binding.capture.source.source_id)
    });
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
            | domain::structure::VersionSelection::Storage { .. }
    ) && context.request.goals.iter().any(|goal| {
        matches!(
            goal,
            domain::structure::StructureGoal::Inventory
                | domain::structure::StructureGoal::Analyze
                | domain::structure::StructureGoal::NamespaceQuery
        )
    })
}
