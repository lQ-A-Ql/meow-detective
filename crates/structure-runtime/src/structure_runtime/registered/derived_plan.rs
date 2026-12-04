use domain::structure::{
    ByteRange, ConflictReason, MetadataFailure, ReadOperationPlan, SourceRevisionRef, TargetFailure,
};
use evidence_access::structure_access::{plan_registered_read_operations, RegisteredMappingError};
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;

use super::super::{ActivityDefinition, ExecutionContext, RuntimeError};

pub(super) fn build(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    source: &SourceRevisionRef,
    range: ByteRange,
) -> Result<Option<ReadOperationPlan>, RuntimeError> {
    let kind = DataSourceRepo::new(context.connection)
        .source_kind(&domain::DataSourceId(source.source_id.clone()))?;
    match kind {
        domain::DataSourceKind::CephRbd => return Ok(None),
        domain::DataSourceKind::MdRaid | domain::DataSourceKind::LvmLogicalVolume => {}
        _ => return Err(super::derived::unsupported()),
    }
    let plan = plan_registered_read_operations(
        context.connection,
        context.case_root,
        source,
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
    Ok(Some(plan))
}

pub(super) fn mapping_error(error: RegisteredMappingError) -> RuntimeError {
    if let Some(resource) = source_kernel::resource_budget::ResourceError::find(&error) {
        return super::super::proof_state::classify(resource.into_io());
    }
    match error {
        RegisteredMappingError::Changed => super::derived::conflict(ConflictReason::InputChanged),
        RegisteredMappingError::MissingVersion => {
            super::derived::conflict(ConflictReason::NativeVersion)
        }
        RegisteredMappingError::Cycle => super::derived::conflict(ConflictReason::MemberIdentity),
        RegisteredMappingError::MissingInput => {
            RuntimeError::Target(TargetFailure::MissingEvidence {
                requirement: domain::structure::EvidenceRequirement::BackingVersion,
            })
        }
        RegisteredMappingError::Unsupported => super::derived::unsupported(),
        RegisteredMappingError::Access(error) => super::range::target_error(error),
        RegisteredMappingError::Database(error) => {
            super::super::native_catalog::catalog_database_error(error)
        }
        RegisteredMappingError::Lvm(evidence_access::lvm::LvmPlanError::Io(error))
        | RegisteredMappingError::Mapping(evidence_access::lvm::LvmRangePlanError::Plan(
            evidence_access::lvm::LvmPlanError::Io(error),
        ))
        | RegisteredMappingError::Md(evidence_access::mdraid::MdRaidPlanError::Io(error)) => {
            super::super::proof_state::classify(error)
        }
        RegisteredMappingError::Lvm(
            evidence_access::lvm::LvmPlanError::SourceContentChanged
            | evidence_access::lvm::LvmPlanError::InvalidContentIdentity,
        )
        | RegisteredMappingError::Mapping(evidence_access::lvm::LvmRangePlanError::Plan(
            evidence_access::lvm::LvmPlanError::SourceContentChanged
            | evidence_access::lvm::LvmPlanError::InvalidContentIdentity,
        ))
        | RegisteredMappingError::Md(
            evidence_access::mdraid::MdRaidPlanError::SourceContentChanged
            | evidence_access::mdraid::MdRaidPlanError::InvalidContentIdentity,
        ) => super::derived::conflict(ConflictReason::InputChanged),
        RegisteredMappingError::Io(error) => super::super::proof_state::classify(error),
        RegisteredMappingError::Overflow => RuntimeError::Capacity,
        _ => RuntimeError::Target(TargetFailure::CorruptMetadata {
            reason: MetadataFailure::InvalidStructure,
        }),
    }
}
