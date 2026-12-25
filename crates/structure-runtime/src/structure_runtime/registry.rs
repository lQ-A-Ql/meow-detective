use domain::structure::{
    canonical_identity, CapabilityKind, RunOwner, SourceCaptureRef, StructureRequest,
    StructureStage,
};
use std::collections::{BTreeMap, BTreeSet};

use super::{
    frontier::{BindingPrerequisite, CapabilityEntry, CapabilityIndex},
    ActivityDefinition, ActivityOutput, ExecutionContext, RuntimeError,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExecutableDescriptor {
    pub adapter_id: String,
    pub adapter_version: String,
    pub operation_id: String,
    pub stage: StructureStage,
    pub input_kind: CapabilityKind,
    pub input_role: String,
}

impl ExecutableDescriptor {
    pub fn validate(&self) -> Result<(), RuntimeError> {
        if [
            &self.adapter_id,
            &self.adapter_version,
            &self.operation_id,
            &self.input_role,
        ]
        .iter()
        .any(|value| value.trim().is_empty())
        {
            return Err(RuntimeError::InvalidRegistration);
        }
        Ok(())
    }
}

pub struct BindingContext<'a> {
    pub request: &'a StructureRequest,
    pub changed: &'a CapabilityEntry,
    pub(crate) capabilities: &'a CapabilityIndex,
    pub(crate) admitted_captures: &'a BTreeMap<String, SourceCaptureRef>,
    pub(crate) source_queries: Option<&'a SourceBindingQueries<'a>>,
}

pub(crate) struct SourceBindingQueries<'a> {
    pub connection: persistence_sqlite::CaseReadView<'a>,
    pub case_root: &'a std::path::Path,
    pub owner: &'a RunOwner,
    pub cancel: &'a std::sync::atomic::AtomicBool,
    pub target_ids: &'a std::collections::BTreeSet<String>,
    pub settling_inventory: bool,
}

impl BindingContext<'_> {
    pub(in crate::structure_runtime) fn target_selected(
        &self,
        target: &domain::structure::TargetSelector,
    ) -> bool {
        self.request.targets.is_empty()
            || self.source_queries.is_none_or(|queries| {
                target
                    .identity()
                    .is_ok_and(|id| queries.target_ids.contains(&id))
            })
    }

    pub(in crate::structure_runtime) fn source_queries(
        &self,
    ) -> Result<&SourceBindingQueries<'_>, RuntimeError> {
        self.source_queries.ok_or(RuntimeError::InvalidDefinition)
    }
}

impl BindingContext<'_> {
    pub fn source_capture_for_view(
        &self,
        view_id: &str,
    ) -> Result<Option<&SourceCaptureRef>, RuntimeError> {
        for capture in self.admitted_captures.values() {
            if canonical_identity("registered-source-view-v1", capture)? == view_id
                || canonical_identity("native-source-view-v1", capture)? == view_id
                || (self.changed.capability.view_id == view_id
                    && self.changed.native_roles.contains(&canonical_identity(
                        "registered-derived-capture-v1",
                        capture,
                    )?))
            {
                return Ok(Some(capture));
            }
        }
        Ok(None)
    }
}

pub enum BindingDecision {
    NotMatched,
    Deferred,
    AwaitInventory,
    Rejected(Vec<domain::structure::TargetResult>),
    RequiresEvidence {
        candidate_id: String,
        prerequisites: BTreeSet<BindingPrerequisite>,
        result: Box<domain::structure::TargetResult>,
    },
    Bound(Vec<ActivityDefinition>),
}

pub struct BindingPage {
    pub decision: BindingDecision,
    pub next_position: Option<u32>,
}

impl BindingPage {
    pub(in crate::structure_runtime) fn definitions(
        definitions: impl IntoIterator<Item = Result<ActivityDefinition, RuntimeError>>,
        position: u32,
        limit: usize,
        byte_limit: u64,
    ) -> Result<Self, RuntimeError> {
        let mut definitions = definitions.into_iter().peekable();
        let mut page = Vec::new();
        let mut bytes = 0u64;
        while page.len() < limit {
            let Some(definition) = definitions.next() else {
                break;
            };
            let definition = definition?;
            let required = bytes
                + serde_json::to_vec(&definition)
                    .map_err(|_| RuntimeError::InvalidDefinition)?
                    .len() as u64;
            if required > byte_limit {
                if page.is_empty() {
                    return Err(RuntimeError::resource_limit(
                        domain::structure::ResourceKind::Bytes,
                        required,
                        byte_limit,
                    ));
                }
                return Ok(Self {
                    next_position: Some(position + page.len() as u32),
                    decision: BindingDecision::Bound(page),
                });
            }
            bytes = required;
            page.push(definition);
        }
        let next_position = definitions.peek().map(|_| position + page.len() as u32);
        Ok(Self {
            decision: BindingDecision::Bound(page),
            next_position,
        })
    }
}

pub trait StructureOperation: Send + Sync {
    fn descriptor(&self) -> ExecutableDescriptor;

    /// Resources that must be available before dispatch, in addition to the output page.
    fn dispatch_floor(&self) -> source_kernel::resources::Resources {
        source_kernel::resources::Resources::default()
    }
    /// Reserve an operation-specific exclusive slot before consuming worker resources.
    /// None leaves the activity ready without spending an admission retry.
    fn try_reserve_dispatch(
        &self,
        _activity: &ActivityDefinition,
    ) -> Result<Option<Box<dyn Send>>, RuntimeError> {
        Ok(Some(Box::new(())))
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError>;
    fn bind_page(
        &self,
        context: &BindingContext<'_>,
        position: u32,
        limit: usize,
    ) -> Result<BindingPage, RuntimeError> {
        let decision = self.bind(context)?;
        if let BindingDecision::Bound(definitions) = decision {
            return BindingPage::definitions(
                definitions.into_iter().skip(position as usize).map(Ok),
                position,
                limit,
                context.request.resource_policy.page_bytes,
            );
        }
        if position != 0 {
            return Err(RuntimeError::InvalidDefinition);
        }
        Ok(BindingPage {
            decision,
            next_position: None,
        })
    }
    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError>;

    fn restore(
        &self,
        _activity: &ActivityDefinition,
        _output: &ActivityOutput,
        _context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        Ok(())
    }
}

pub struct ExecutableRegistry {
    limit: usize,
    operations: BTreeMap<(String, String), RegisteredOperation>,
}

struct RegisteredOperation {
    descriptor: ExecutableDescriptor,
    operation: Box<dyn StructureOperation>,
}

impl StructureOperation for RegisteredOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        self.descriptor.clone()
    }

    fn dispatch_floor(&self) -> source_kernel::resources::Resources {
        self.operation.dispatch_floor()
    }

    fn try_reserve_dispatch(
        &self,
        activity: &ActivityDefinition,
    ) -> Result<Option<Box<dyn Send>>, RuntimeError> {
        self.operation.try_reserve_dispatch(activity)
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        self.operation.bind(context)
    }

    fn bind_page(
        &self,
        context: &BindingContext<'_>,
        position: u32,
        limit: usize,
    ) -> Result<BindingPage, RuntimeError> {
        self.operation.bind_page(context, position, limit)
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        self.operation.execute(activity, context)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        self.operation.restore(activity, output, context)
    }
}

impl ExecutableRegistry {
    pub fn new(limit: usize) -> Result<Self, RuntimeError> {
        if limit == 0 {
            return Err(RuntimeError::Capacity);
        }
        Ok(Self {
            limit,
            operations: BTreeMap::new(),
        })
    }

    pub fn register(&mut self, operation: Box<dyn StructureOperation>) -> Result<(), RuntimeError> {
        let descriptor = operation.descriptor();
        descriptor.validate()?;
        let key = (
            descriptor.adapter_id.clone(),
            descriptor.operation_id.clone(),
        );
        if self.operations.contains_key(&key) {
            return Err(RuntimeError::DuplicateRegistration);
        }
        if self.operations.len() >= self.limit {
            return Err(RuntimeError::Capacity);
        }
        self.operations.insert(
            key,
            RegisteredOperation {
                descriptor,
                operation,
            },
        );
        Ok(())
    }

    pub fn get(&self, adapter_id: &str, operation_id: &str) -> Option<&dyn StructureOperation> {
        self.operations
            .get(&(adapter_id.to_owned(), operation_id.to_owned()))
            .map(|registered| registered as &dyn StructureOperation)
    }

    pub fn matching(&self, entry: &CapabilityEntry) -> Vec<&dyn StructureOperation> {
        self.operations
            .values()
            .filter(|operation| {
                operation.descriptor.input_kind == entry.capability.kind
                    && entry
                        .native_roles
                        .contains(&operation.descriptor.input_role)
            })
            .map(|registered| registered as &dyn StructureOperation)
            .collect()
    }

    pub fn descriptors(&self) -> Vec<ExecutableDescriptor> {
        self.operations
            .values()
            .map(|operation| operation.descriptor())
            .collect()
    }
}
