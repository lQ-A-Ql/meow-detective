use std::collections::BTreeSet;

use domain::structure::{CancellationScope, RunOwner, StructureBootstrapSourceKind, TargetFailure};
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureRunControlRepo;

use crate::structure_intake_service::StructureIntakeServiceError;

pub(super) fn admit(
    kind: StructureBootstrapSourceKind,
    cancel: &std::sync::atomic::AtomicBool,
) -> Result<source_kernel::resources::Workspace, super::StructureRunServiceError> {
    use source_kernel::resources::current_pool;
    use source_kernel::resources::Resources;
    use source_kernel::resources::MIB;
    use source_kernel::resources::WORKSPACE_BYTES;
    let reservation = match kind {
        StructureBootstrapSourceKind::E01File => Resources {
            bytes: 1024 * MIB,
            metadata: 258 * MIB,
            ..Default::default()
        },
        StructureBootstrapSourceKind::RawFile
        | StructureBootstrapSourceKind::FlatVmdk
        | StructureBootstrapSourceKind::VirtualDiskFile => {
            source_kernel::source_runtime::raw_parse_request()
        }
        _ => Resources {
            bytes: WORKSPACE_BYTES,
            ..Default::default()
        },
    };
    let pool = current_pool();
    let available = pool.available();
    if kind == StructureBootstrapSourceKind::E01File
        && (available.bytes < reservation.bytes || available.metadata < reservation.metadata)
    {
        source_kernel::resources::clear_e01_reader_cache();
    }
    pool.workspace_for(reservation, cancel)
        .map_err(crate::structure_runtime::run_resources::RunResourceError::from)
        .map_err(crate::structure_runtime::RuntimeError::from)
        .map_err(super::StructureRunServiceError::from)
}

pub(super) fn require_active(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    owner: &RunOwner,
    consumers: &BTreeSet<String>,
) -> Result<(), StructureIntakeServiceError> {
    let controls = StructureRunControlRepo::new(connection);
    let scope = match controls.cancellation(owner)? {
        Some(RunControlScope::Run) => CancellationScope::Run,
        Some(RunControlScope::Targets { target_ids }) => {
            let aliases = controls.bootstrap_aliases(owner)?;
            if consumers.iter().any(|consumer| {
                !target_ids.contains(consumer)
                    && !aliases
                        .get(consumer)
                        .is_some_and(|source| target_ids.contains(source))
            }) {
                return Ok(());
            }
            CancellationScope::Target
        }
        None => return Ok(()),
    };
    Err(StructureIntakeServiceError::Input(
        TargetFailure::Cancelled { scope },
    ))
}

pub(super) fn fail_admission(
    execution: crate::structure_intake_service::StructureIntakeExecution<'_>,
    error: super::StructureRunServiceError,
) -> Result<domain::structure::StructureBootstrapResult, super::StructureRunServiceError> {
    let Some(failure) = super::bootstrap_observation::target_failure(&error) else {
        return Err(error);
    };
    let input = &execution.definition.input;
    if !persistence_sqlite::repositories::StructureIntakeRepo::new(execution.connection).claim(
        &input.case_id,
        &input.ticket_id,
        execution.owner_id,
    )? {
        return Err(StructureIntakeServiceError::LostOwner.into());
    }
    Ok(crate::structure_intake_service::fail_structure_intake_observation(execution, failure)?)
}
