use domain::structure::{
    CapabilityKind, StructureGoal, StructureStage, TargetCoverage, TargetSelector, VersionSelection,
};

use super::{
    super::{
        ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
        ExecutionContext, RuntimeError, StructureOperation,
    },
    NATIVE_CATALOG_NAMESPACE_ROLE, NATIVE_CATALOG_VERSION,
};

pub(super) struct NamespaceOperation;

impl StructureOperation for NamespaceOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: "native-namespace".into(),
            adapter_version: NATIVE_CATALOG_VERSION.into(),
            operation_id: "traverse-native-namespace".into(),
            stage: StructureStage::ReadVerification,
            input_kind: CapabilityKind::Namespace,
            input_role: NATIVE_CATALOG_NAMESPACE_ROLE.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        let TargetCoverage::Namespace(coverage) = &context.changed.capability.coverage else {
            return Err(RuntimeError::InvalidDefinition);
        };
        if !context.request.goals.iter().any(|goal| {
            matches!(
                goal,
                StructureGoal::Inventory
                    | StructureGoal::Analyze
                    | StructureGoal::NamespaceQuery
                    | StructureGoal::RangeRead
                    | StructureGoal::DeepVerify
                    | StructureGoal::Export
            )
        }) {
            return Ok(BindingDecision::NotMatched);
        }
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id }
                if view_id == &context.changed.capability.view_id => {}
            _ => return Ok(BindingDecision::NotMatched),
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Err(RuntimeError::InvalidDefinition);
        };
        let mut targets = context
            .request
            .targets
            .iter()
            .filter(|target| {
                target.view_id() == context.changed.capability.view_id
                    && match target {
                        TargetSelector::Namespace {
                            namespace_snapshot, ..
                        }
                        | TargetSelector::File {
                            namespace_snapshot,
                            stream: None,
                            range: None,
                            ..
                        } => namespace_snapshot == &coverage.context.version.native_value,
                        _ => false,
                    }
            })
            .cloned()
            .collect::<Vec<_>>();
        if context.request.targets.is_empty() {
            targets.push(TargetSelector::Namespace {
                view_id: context.changed.capability.view_id.clone(),
                namespace_snapshot: coverage.context.version.native_value.clone(),
                root_id: coverage.root_id.clone(),
                query: domain::structure::NamespaceQuery {
                    filters: Default::default(),
                    fields: std::collections::BTreeSet::from([
                        source_kernel::source_runtime::namespace_snapshot::FILE_NAMESPACE_PROJECTION.into()
                    ]),
                    ordering: domain::structure::NamespaceOrdering::Native {
                        ordering_id: coverage.ordering_id.clone(),
                    },
                    page_size: context.request.resource_policy.page_rows,
                    cursor: None,
                },
            });
        }
        let activities = targets
            .into_iter()
            .map(|target| {
                super::namespace_definition::definition(
                    context.request,
                    capture,
                    context.changed,
                    target,
                )
            })
            .collect::<Result<Vec<_>, _>>()?;
        if activities.is_empty() {
            return Ok(BindingDecision::NotMatched);
        }
        Ok(BindingDecision::Bound(activities))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        super::namespace_execution::execute(activity, context)
    }
}
