use domain::structure::{
    CapabilityKind, StructureStage, TargetCoverage, TargetSelector, VersionSelection,
};

use super::{
    super::{
        ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, BindingPage,
        ExecutableDescriptor, ExecutionContext, RuntimeError, StructureOperation,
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
        Ok(self.bind_page(context, 0, usize::MAX)?.decision)
    }

    fn bind_page(
        &self,
        context: &BindingContext<'_>,
        position: u32,
        limit: usize,
    ) -> Result<BindingPage, RuntimeError> {
        let not_matched = || BindingPage {
            decision: BindingDecision::NotMatched,
            next_position: None,
        };
        let TargetCoverage::Namespace(coverage) = &context.changed.capability.coverage else {
            return Err(RuntimeError::InvalidDefinition);
        };
        if !super::operation::needs_catalog(context) {
            return Ok(not_matched());
        }
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id }
                if view_id == &context.changed.capability.view_id => {}
            VersionSelection::Historical { boundary } if boundary == &coverage.context.version => {}
            _ => return Ok(not_matched()),
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Err(RuntimeError::InvalidDefinition);
        };
        let targets = context
            .request
            .targets
            .iter()
            .filter(|target| {
                context.target_selected(target)
                    && target.view_id() == context.changed.capability.view_id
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
            .cloned();
        let default = if context.request.targets.is_empty() {
            Some(TargetSelector::Namespace {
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
            })
        } else {
            None
        };
        let activities = targets
            .chain(default)
            .skip(position as usize)
            .map(|target| {
                super::namespace_definition::definition(
                    context.request,
                    capture,
                    context.changed,
                    target,
                )
            });
        BindingPage::definitions(
            activities,
            position,
            limit,
            context.request.resource_policy.page_bytes,
        )
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        super::namespace_execution::execute(activity, context)
    }
}
