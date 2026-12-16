use domain::structure::{ByteRange, ConflictReason, MetadataFailure, SourceRevisionRef};
use evidence_access::structure_access::{
    prepare_registered_read_operations, RegisteredMappingError, RegisteredPreparedPlan,
};
use persistence_sqlite::repositories::DataSourceRepo;

use super::super::{ActivityDefinition, ExecutionContext, RuntimeError};

pub(super) fn build(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    range: ByteRange,
) -> Result<RegisteredPreparedPlan, RuntimeError> {
    let kind = DataSourceRepo::new(&context.connection)
        .source_kind(&domain::DataSourceId(source.source_id.clone()))?;
    match kind {
        domain::DataSourceKind::CephRbd
        | domain::DataSourceKind::MdRaid
        | domain::DataSourceKind::LvmLogicalVolume => {}
        _ => return Err(super::derived::unsupported()),
    }
    let scope = context
        .resources
        .source_scope(&context.connection, context.case_root, source)
        .map_err(super::range::target_error)?;
    let prepared = prepare_registered_read_operations(
        &context.connection,
        context.case_root,
        scope,
        range,
        context.cancel,
    )
    .map_err(mapping_error)?;
    let selector = activity
        .subject
        .target()
        .ok_or(RuntimeError::InvalidDefinition)?;
    let target = selector
        .identity()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let plan = prepared.plan();
    let root = plan
        .operations
        .iter()
        .find(|node| node.id == plan.root_operation_id)
        .ok_or(RuntimeError::InvalidOutput)?;
    if plan.view_id != selector.view_id()
        || plan.target_id != target
        || root.view_id != plan.view_id
        || root.output_range != range
    {
        return Err(super::derived::conflict(ConflictReason::NativeVersion));
    }
    Ok(prepared)
}

pub(super) fn mapping_error(error: RegisteredMappingError) -> RuntimeError {
    if let Some(resource) = source_kernel::resources::ResourceError::find(&error) {
        return super::super::proof_state::classify(resource.into_io());
    }
    match error {
        RegisteredMappingError::Changed => super::derived::conflict(ConflictReason::InputChanged),
        RegisteredMappingError::MissingVersion => {
            super::derived::conflict(ConflictReason::NativeVersion)
        }
        RegisteredMappingError::Cycle => super::derived::conflict(ConflictReason::MemberIdentity),
        RegisteredMappingError::MissingInput => {
            RuntimeError::missing(domain::structure::EvidenceRequirement::BackingVersion)
        }
        RegisteredMappingError::Unsupported => super::derived::unsupported(),
        RegisteredMappingError::Access(error) => super::range::target_error(error),
        RegisteredMappingError::Database(error) => {
            super::super::native_catalog::catalog_database_error(error)
        }
        RegisteredMappingError::Lvm(evidence_access::storage_pools::LvmPlanError::Io(error))
        | RegisteredMappingError::Mapping(
            evidence_access::storage_pools::LvmRangePlanError::Plan(
                evidence_access::storage_pools::LvmPlanError::Io(error),
            ),
        )
        | RegisteredMappingError::Md(evidence_access::storage_pools::MdRaidPlanError::Io(error)) => {
            super::super::proof_state::classify(error)
        }
        RegisteredMappingError::Lvm(
            evidence_access::storage_pools::LvmPlanError::SourceContentChanged
            | evidence_access::storage_pools::LvmPlanError::InvalidContentIdentity,
        )
        | RegisteredMappingError::Mapping(
            evidence_access::storage_pools::LvmRangePlanError::Plan(
                evidence_access::storage_pools::LvmPlanError::SourceContentChanged
                | evidence_access::storage_pools::LvmPlanError::InvalidContentIdentity,
            ),
        )
        | RegisteredMappingError::Md(
            evidence_access::storage_pools::MdRaidPlanError::SourceContentChanged
            | evidence_access::storage_pools::MdRaidPlanError::InvalidContentIdentity,
        ) => super::derived::conflict(ConflictReason::InputChanged),
        RegisteredMappingError::Io(error) => super::super::proof_state::classify(error),
        RegisteredMappingError::Overflow => RuntimeError::Capacity,
        _ => RuntimeError::corrupt(MetadataFailure::InvalidStructure),
    }
}
