use std::{collections::BTreeMap, sync::Arc};

use domain::structure::{
    canonical_identity, CapabilityKind, SourceCaptureRef, StructureGoal, StructureStage,
    TargetSelector, VersionSelection,
};
use import_core::catalog::ImportEventSink;
use import_core::catalog::ImportProfiler;

use super::super::{
    native_discovery::{catalog_input_bindings, BLUESTORE_CANDIDATE_ROLE},
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutionContext, RuntimeError, StructureOperation,
};
use super::{
    definition::{native_catalog_activity_with_parents, published_catalog_activity},
    NativeCatalogInput, NATIVE_CATALOG_ADAPTER, NATIVE_CATALOG_OPERATION,
    NATIVE_CATALOG_SOURCE_ROLE, NATIVE_CATALOG_VERSION,
};

pub(super) struct NativeCatalogOperation {
    inputs: Arc<BTreeMap<String, NativeCatalogInput>>,
    kind: CapabilityKind,
    role: &'static str,
    import_events: Option<Arc<dyn ImportEventSink + Send>>,
    profiler: Option<ImportProfiler>,
}

impl NativeCatalogOperation {
    pub(super) fn new(
        inputs: Arc<BTreeMap<String, NativeCatalogInput>>,
        kind: CapabilityKind,
        role: &'static str,
        import_events: Option<Arc<dyn ImportEventSink + Send>>,
        profiler: Option<ImportProfiler>,
    ) -> Self {
        Self {
            inputs,
            kind,
            role,
            import_events,
            profiler,
        }
    }
}

impl StructureOperation for NativeCatalogOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: NATIVE_CATALOG_ADAPTER.into(),
            adapter_version: NATIVE_CATALOG_VERSION.into(),
            operation_id: operation_id(self.kind, self.role).into(),
            stage: StructureStage::TargetPlanning,
            input_kind: self.kind,
            input_role: self.role.into(),
        }
    }

    fn dispatch_floor(&self) -> source_kernel::resources::Resources {
        let mut floor = if self.role == BLUESTORE_CANDIDATE_ROLE {
            source_kernel::resources::Resources::default()
        } else {
            evidence_access::datasource_service::catalog_reader_floor()
        };
        floor.catalogs = 1;
        floor
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !matches!(
            context.request.version_selection,
            VersionSelection::Current | VersionSelection::Exact { .. }
        ) || !needs_catalog(context)
        {
            return Ok(BindingDecision::NotMatched);
        }
        if matches!(&context.request.version_selection, VersionSelection::Exact { view_id }
            if view_id != &context.changed.capability.view_id)
        {
            return Ok(BindingDecision::NotMatched);
        }
        let capture = context
            .source_capture_for_view(&context.changed.capability.view_id)?
            .or_else(|| {
                context
                    .admitted_captures
                    .get(&context.changed.capability.target_id)
            });
        let Some(capture) = capture else {
            return Ok(BindingDecision::NotMatched);
        };
        let input = self.inputs.get(&key(capture)?);
        let query = input.is_none_or(|input| {
            matches!(
                input.import_config.kind,
                domain::DataSourceKind::MdRaid
                    | domain::DataSourceKind::LvmLogicalVolume
                    | domain::DataSourceKind::BtrfsPool
            )
        });
        let activity = if query {
            published_catalog_activity(context.request, capture, context.changed)?
        } else {
            native_catalog_activity_with_parents(
                context.request,
                capture,
                context.changed,
                catalog_input_bindings(context)?,
                input
                    .ok_or(RuntimeError::InvalidRegistration)?
                    .max_import_workers,
            )?
        };
        Ok(BindingDecision::Bound(vec![activity]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        let capture = activity
            .subject
            .source()
            .ok_or(RuntimeError::InvalidDefinition)?;
        let input = self
            .inputs
            .get(&key(capture)?)
            .ok_or(RuntimeError::InvalidRegistration)?;
        super::execute::execute(
            input,
            activity,
            context,
            self.import_events
                .as_deref()
                .map(|sink| sink as &dyn ImportEventSink),
            self.profiler.as_ref(),
        )
    }
}

fn key(capture: &SourceCaptureRef) -> Result<String, RuntimeError> {
    Ok(canonical_identity("source-capture-v1", capture)?)
}

pub(super) fn index_inputs(
    inputs: Vec<NativeCatalogInput>,
) -> Result<Arc<BTreeMap<String, NativeCatalogInput>>, RuntimeError> {
    let mut indexed = BTreeMap::new();
    for input in inputs {
        input
            .capture
            .validate()
            .map_err(|_| RuntimeError::InvalidRegistration)?;
        if input.job_id.0.trim().is_empty()
            || input.max_import_workers == Some(0)
            || indexed.insert(key(&input.capture)?, input).is_some()
        {
            return Err(RuntimeError::InvalidRegistration);
        }
    }
    Ok(Arc::new(indexed))
}

pub(super) fn operation_id(kind: CapabilityKind, role: &str) -> &'static str {
    match (kind, role) {
        (CapabilityKind::AcquiredBytes, BLUESTORE_CANDIDATE_ROLE) => "build-bluestore-catalog",
        (CapabilityKind::BlockRange, BLUESTORE_CANDIDATE_ROLE) => "build-block-bluestore-catalog",
        (CapabilityKind::AcquiredBytes, NATIVE_CATALOG_SOURCE_ROLE) => NATIVE_CATALOG_OPERATION,
        (CapabilityKind::BlockRange, NATIVE_CATALOG_SOURCE_ROLE) => "build-block-source-catalog",
        (CapabilityKind::Namespace, NATIVE_CATALOG_SOURCE_ROLE) => "build-namespace-source-catalog",
        _ => unreachable!("catalog input kind is registered explicitly"),
    }
}

pub(super) fn query_operation_id(kind: CapabilityKind) -> &'static str {
    match kind {
        CapabilityKind::AcquiredBytes => "query-published-catalog",
        CapabilityKind::BlockRange => "query-published-block-catalog",
        CapabilityKind::Namespace => "query-published-namespace-catalog",
        _ => unreachable!("catalog input kind is registered explicitly"),
    }
}

pub(super) fn needs_catalog(context: &BindingContext<'_>) -> bool {
    if !context.request.targets.is_empty()
        && context
            .request
            .targets
            .iter()
            .all(|target| matches!(target, TargetSelector::Block { .. }))
    {
        return false;
    }
    context.request.goals.iter().any(|goal| {
        matches!(
            goal,
            StructureGoal::Inventory
                | StructureGoal::Analyze
                | StructureGoal::NamespaceQuery
                | StructureGoal::RangeRead
                | StructureGoal::DeepVerify
                | StructureGoal::Export
        )
    })
}
