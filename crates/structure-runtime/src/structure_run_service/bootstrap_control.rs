use std::collections::BTreeSet;

use domain::structure::{CancellationScope, RunOwner, StructureBootstrapSourceKind, TargetFailure};
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureRunControlRepo;

use crate::structure_intake_service::StructureIntakeServiceError;

pub(super) fn admit(
    kind: StructureBootstrapSourceKind,
    cancel: &std::sync::atomic::AtomicBool,
    deadline_unix_ms: Option<u64>,
) -> Result<source_kernel::resources::Workspace, super::StructureRunServiceError> {
    use source_kernel::resources::current_pool;
    use source_kernel::resources::Resources;
    use source_kernel::resources::WORKSPACE_BYTES;
    let pool = current_pool();
    if matches!(
        kind,
        StructureBootstrapSourceKind::RawFile | StructureBootstrapSourceKind::E01File
    ) {
        // Ordinary metadata parsing owns its real peak inside the factory and
        // shrinks afterwards. The bootstrap wrapper must not retain that peak
        // through catalog enumeration and publication.
        evidence_core::reader::check_read_control(cancel, deadline_unix_ms)?;
        return pool
            .bounded_scope(pool.static_limits(), deadline_unix_ms)
            .map_err(crate::structure_runtime::run_resources::RunResourceError::from)
            .map_err(crate::structure_runtime::RuntimeError::from)
            .map_err(super::StructureRunServiceError::from);
    }
    let reservation = match kind {
        StructureBootstrapSourceKind::FlatVmdk | StructureBootstrapSourceKind::VirtualDiskFile => {
            source_kernel::source_runtime::raw_parse_request()
        }
        _ => Resources {
            bytes: WORKSPACE_BYTES,
            ..Default::default()
        },
    };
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

#[cfg(test)]
#[path = "../../tests/unit/structure_run_service/bootstrap_control.rs"]
mod tests;
